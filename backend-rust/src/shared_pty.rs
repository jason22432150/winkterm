//! Ephemeral authenticated one-shot offers to a user-launched PTY helper.
//! Never writes keyboard bytes, runs commands, or consumes terminal output.
use crate::{ai_target::{BoundTarget,TargetSpec},auth::{token_digest_from_header,ApiLease},server::{require_transfer_lease,AppState}};
use axum::{extract::{DefaultBodyLimit,Path,State},http::{header,HeaderMap,StatusCode},response::{IntoResponse,Response},routing::{delete,get,post},Extension,Json,Router};
use serde::{Deserialize,Serialize};use serde_json::json;use sha2::{Digest,Sha256};use std::{collections::HashMap,sync::{Arc,Mutex},time::{Duration,Instant}};use subtle::ConstantTimeEq;use uuid::Uuid;

const OPEN_TTL:Duration=Duration::from_secs(120);
const OFFER_TTL:Duration=Duration::from_secs(30);
const MAX_MAILBOXES:usize=32;
const MAX_PER_OWNER:usize=4;
#[derive(Clone,Debug,PartialEq,Eq,Deserialize,Serialize)]
#[serde(try_from="String",into="String")]
enum Action{Cwd,System,Utc,DockerPs,DockerPsAll,DockerStats,ListHere,Mkdir(String),ListDir(String),DockerLogs(String)}
fn valid_name(name:&str)->bool{
 let b=name.as_bytes();
 (1..=48).contains(&b.len())&&b[0].is_ascii_alphanumeric()&&
 b[1..].iter().all(|c|c.is_ascii_alphanumeric()||matches!(*c,b'.'|b'_'|b'-'))
}
fn valid_container(id:&str)->bool{(12..=64).contains(&id.len())&&is_hex(id,id.len())}
impl TryFrom<String> for Action{
 type Error=&'static str;
 fn try_from(value:String)->Result<Self,Self::Error>{
  Ok(match value.as_str(){
   "cwd"=>Self::Cwd,"system"=>Self::System,"utc"=>Self::Utc,
   "docker_ps"=>Self::DockerPs,"docker_ps_all"=>Self::DockerPsAll,"docker_stats"=>Self::DockerStats,"list_here"=>Self::ListHere,
   other=>match other.split_once(':'){
    Some(("mkdir",name)) if valid_name(name)=>Self::Mkdir(name.to_owned()),
    Some(("list_dir",name)) if valid_name(name)=>Self::ListDir(name.to_owned()),
    Some(("docker_logs",id)) if valid_container(id)=>Self::DockerLogs(id.to_owned()),
    _=>return Err("Unsupported shared terminal action"),
   }
  })
 }
}
impl From<Action> for String{
 fn from(a:Action)->Self{
  match a{
   Action::Cwd=>"cwd".into(),Action::System=>"system".into(),Action::Utc=>"utc".into(),
   Action::DockerPs=>"docker_ps".into(),Action::DockerPsAll=>"docker_ps_all".into(),Action::DockerStats=>"docker_stats".into(),Action::ListHere=>"list_here".into(),
   Action::Mkdir(name)=>format!("mkdir:{name}"),Action::ListDir(name)=>format!("list_dir:{name}"),Action::DockerLogs(id)=>format!("docker_logs:{id}"),
  }
 }
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct OpenRequest{target:TargetSpec}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct OfferRequest{actions:Vec<Action>,confirmed:bool,#[serde(default)] automatic:Option<bool>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct TakeRequest{token:String}
#[derive(Clone)]
struct Mailbox{lease:ApiLease,credential:[u8;32],target:BoundTarget,token_hash:[u8;32],expires:Instant,ready_seen:bool,consumed:bool,offer:Option<Vec<Action>>}
#[derive(Default)]
struct Registry(Mutex<HashMap<String,Mailbox>>);
fn fresh_id()->String{Uuid::new_v4().simple().to_string()}
fn hash(token:&str)->[u8;32]{Sha256::digest(token.as_bytes()).into()}
fn is_hex(value:&str,len:usize)->bool{value.len()==len&&value.bytes().all(|c|c.is_ascii_digit()||(b'a'..=b'f').contains(&c))}
fn actions_valid(a:&[Action],automatic:Option<bool>)->bool{
 if !(1..=3).contains(&a.len())||!a.iter().enumerate().all(|(i,x)|!a[..i].contains(x)){return false;}
 let diagnostics=a.iter().all(|x|matches!(x,Action::Cwd|Action::System|Action::Utc));
 // The bounded automatic consent applies ONLY to original diagnostics.
 // A predeclared executable operation must be an explicitly confirmed,
 // single-action offer. Never combine it with another action.
 diagnostics||(automatic==Some(false)&&a.len()==1)
}
fn unavailable()->Response{error(StatusCode::NOT_FOUND,"Shared terminal offer unavailable")}
fn invalid()->Response{error(StatusCode::BAD_REQUEST,"Invalid shared terminal request")}
fn busy()->Response{error(StatusCode::CONFLICT,"Shared terminal mailbox busy")}
fn error(code:StatusCode,detail:&'static str)->Response{(code,[(header::CACHE_CONTROL,"no-store")],Json(json!({"detail":detail}))).into_response()}
fn ok(value:serde_json::Value)->Response{([(header::CACHE_CONTROL,"no-store")],Json(value)).into_response()}
fn same_owner(m:&Mailbox,l:&ApiLease,credential:&[u8;32])->bool{m.lease.owner_id()==l.owner_id()&&bool::from(m.credential.ct_eq(credential))}
fn helper_headers(h:&HeaderMap)->bool{!h.keys().any(|k|matches!(k.as_str(),"cookie"|"origin"|"referer"|"authorization"|"x-access-key"|"x-winkterm-session")||k.as_str().starts_with("sec-fetch-"))}
fn target_live(m:&Mailbox,s:&AppState)->bool{match &m.target.spec{TargetSpec::Local{..}=>m.target.local_handle_valid(&s.sessions),TargetSpec::Ssh{..}=>m.target.ssh_handle(&s.ssh_sessions,m.lease.owner_id()).is_some()}}
fn owner_origin(h:&HeaderMap,s:&AppState)->bool{crate::auth::origin_allowed(h,&s.config)}
pub(crate) fn routes()->Router<AppState>{
 Router::new().route("/api/shared-pty/bootstrap",get(bootstrap)).route("/api/shared-pty/open",post(open)).route("/api/shared-pty/{id}/offer",post(offer)).route("/api/shared-pty/{id}/take",post(take)).route("/api/shared-pty/{id}/check",post(check)).route("/api/shared-pty/{id}",delete(revoke)).layer(DefaultBodyLimit::max(1024)).layer(Extension(Arc::new(Registry::default())))
}
// Immutable release asset only: no mailbox, credential or user data. The
// short terminal launcher pins these exact bytes before compiling/executing.
async fn bootstrap()->Response{
 ([(header::CONTENT_TYPE,"text/plain; charset=utf-8"),(header::CACHE_CONTROL,"no-store"),(header::X_CONTENT_TYPE_OPTIONS,"nosniff")],include_str!("shared_pty_helper.py")).into_response()
}
async fn open(State(s):State<AppState>,Extension(r):Extension<Arc<Registry>>,h:HeaderMap,Json(req):Json<OpenRequest>)->Response{
 if !owner_origin(&h,&s){return unavailable();}
 let lease=match require_transfer_lease(&h,&s).await {Ok((_,lease))=>lease,Err(_response)=>{
  #[cfg(test)] eprintln!("shared-pty/open diagnostic: transfer lease rejected ({})",_response.status());
  return unavailable();
 }};
 let Some(credential)=token_digest_from_header(&h)else{return unavailable();};
 let target=match BoundTarget::resolve(req.target,&lease,&s.sessions,&s.ssh_sessions).await {Ok(target)=>target,Err(_reason)=>{
  #[cfg(test)] eprintln!("shared-pty/open diagnostic: target resolution rejected: {_reason}");
  return unavailable();
 }};
 let id=fresh_id();let token=fresh_id()+&fresh_id();let now=Instant::now();
 let candidate=Mailbox{lease,credential,target,token_hash:hash(&token),expires:now+OPEN_TTL,ready_seen:false,consumed:false,offer:None};
 let Ok(mut map)=r.0.lock()else{return unavailable();};
 if !target_live(&candidate,&s){
  #[cfg(test)] eprintln!("shared-pty/open diagnostic: original PTY no longer live before registry insertion");
  return unavailable();
 }
 map.retain(|_,m|m.expires>now);
 if map.values().any(|m|m.target.spec==candidate.target.spec&&m.lease.owner_id()!=candidate.lease.owner_id()){return busy();}
 map.retain(|_,m|!(m.target.spec==candidate.target.spec&&m.lease.owner_id()==candidate.lease.owner_id()));
 if map.contains_key(&id)||map.len()>=MAX_MAILBOXES||map.values().filter(|m|m.lease.owner_id()==candidate.lease.owner_id()).count()>=MAX_PER_OWNER{return busy();}
 map.insert(id.clone(),candidate);
 ok(json!({"id":id,"token":token,"expires_in_seconds":120}))
}
fn lookup(r:&Registry,id:&str)->Option<Mailbox>{
 if !is_hex(id,32){return None;}
 let mut map=r.0.lock().ok()?;map.retain(|_,m|m.expires>Instant::now());map.get(id).cloned()
}
async fn offer(State(s):State<AppState>,Extension(r):Extension<Arc<Registry>>,Path(id):Path<String>,h:HeaderMap,Json(req):Json<OfferRequest>)->Response{
 if !owner_origin(&h,&s){return unavailable();}
 if !req.confirmed||!actions_valid(&req.actions,req.automatic){return invalid();}
 let Ok((_,lease))=require_transfer_lease(&h,&s).await else{return unavailable();};
 let Some(credential)=token_digest_from_header(&h)else{return unavailable();};
 let Some(m)=lookup(&r,&id)else{return unavailable();};
 if !same_owner(&m,&lease,&credential)||!m.target.valid(&m.lease,&s.sessions,&s.ssh_sessions).await{return unavailable();}
 let Ok(mut map)=r.0.lock()else{return unavailable();};let now=Instant::now();
 let Some(current)=map.get_mut(&id)else{return unavailable();};
 if current.target.instance!=m.target.instance||current.expires<=now||!target_live(current,&s)||!current.ready_seen{return unavailable();}
 if current.offer.is_some()||current.consumed{return busy();}
 current.expires=current.expires.min(now+OFFER_TTL);
 let seconds=current.expires.saturating_duration_since(now).as_secs();
 if seconds<1{return unavailable();}
 current.offer=Some(req.actions);ok(json!({"accepted":true,"expires_in_seconds":seconds}))
}
async fn take(State(s):State<AppState>,Extension(r):Extension<Arc<Registry>>,Path(id):Path<String>,h:HeaderMap,Json(req):Json<TakeRequest>)->Response{
 if !helper_headers(&h)||!is_hex(&req.token,64){return unavailable();}
 let Some(m)=lookup(&r,&id)else{return unavailable();};
 if !bool::from(m.token_hash.ct_eq(&hash(&req.token)))||!m.target.valid(&m.lease,&s.sessions,&s.ssh_sessions).await{return unavailable();}
 let Ok(mut map)=r.0.lock()else{return unavailable();};
 let Some(current)=map.get_mut(&id)else{return unavailable();};
 if current.target.instance!=m.target.instance||current.expires<=Instant::now()||!target_live(current,&s){return unavailable();}
 if current.consumed{return unavailable();}
 if current.offer.is_none(){current.ready_seen=true;return ok(json!({"actions":[]}));}
 // Consume before response. Keep only the lease tombstone until expiry so
 // an already-running helper may detect revocation. Never reissue actions.
 let Some(actions)=current.offer.take()else{return unavailable();};
 current.consumed=true;
 ok(json!({"actions":actions}))
}
async fn check(State(s):State<AppState>,Extension(r):Extension<Arc<Registry>>,Path(id):Path<String>,h:HeaderMap,Json(req):Json<TakeRequest>)->Response{
 if !helper_headers(&h)||!is_hex(&req.token,64){return unavailable();}
 let Some(m)=lookup(&r,&id)else{return unavailable();};
 if !m.consumed||!bool::from(m.token_hash.ct_eq(&hash(&req.token)))||
    !m.target.valid(&m.lease,&s.sessions,&s.ssh_sessions).await{return unavailable();}
 let Ok(map)=r.0.lock()else{return unavailable();};
 let Some(current)=map.get(&id)else{return unavailable();};
 if current.target.instance!=m.target.instance||!current.consumed||
   current.expires<=Instant::now()||!target_live(current,&s){return unavailable();}
 ok(json!({"active":true}))
}
async fn revoke(State(s):State<AppState>,Extension(r):Extension<Arc<Registry>>,Path(id):Path<String>,h:HeaderMap)->Response{
 if !owner_origin(&h,&s)||!is_hex(&id,32){return unavailable();}
 let Ok((_,lease))=require_transfer_lease(&h,&s).await else{return unavailable();};
 let Some(credential)=token_digest_from_header(&h)else{return unavailable();};
 let Ok(mut map)=r.0.lock()else{return unavailable();};
 if !map.get(&id).is_some_and(|m|same_owner(m,&lease,&credential)){return unavailable();}
 map.remove(&id);(StatusCode::NO_CONTENT,[(header::CACHE_CONTROL,"no-store")]).into_response()
}

#[cfg(test)]mod tests{
 use super::*;use axum::{body::{Body,to_bytes},http::{Request,Method}};use tower::ServiceExt;
 const KEY:&str="shared-pty-fixture-key-123456789";
 // A mailbox never owns the shell. Drain all real test PTYs (including
 // replacements) before the next test rather than leaving their ConPTY
 // reader/writer/supervisor threads to compete with later auth deadlines.
 struct TestSessions(AppState);
 impl std::ops::Deref for TestSessions { type Target=AppState; fn deref(&self)->&AppState{&self.0} }
 impl Drop for TestSessions {
  fn drop(&mut self) {
   let _=self.sessions.shutdown();
   let deadline=std::time::Instant::now()+Duration::from_secs(10);
   while self.sessions.active_workers()!=0 && std::time::Instant::now()<deadline {
    std::thread::sleep(Duration::from_millis(20));
   }
   if !std::thread::panicking() {assert_eq!(self.sessions.active_workers(),0,"local PTY workers did not drain");}
  }
 }
 fn fixture()->(TestSessions,Router){
 let s=AppState{config:Arc::new(crate::config::Config{bind:"127.0.0.1:0".parse().unwrap(),access_key:KEY.into(),allowed_origins:vec!["https://wink.test".into()],database_path:std::path::PathBuf::new(),rbac_accounts:None}),store:Arc::new(crate::storage::Store::in_memory().unwrap()),sessions:Arc::new(crate::terminal::Sessions::default()),ssh_sessions:Arc::new(crate::ssh_terminal::RemoteSessions::default()),upload_sessions:Arc::new(crate::sftp_chunk::UploadRegistry::default()),tickets:Arc::new(crate::tickets::Tickets::default())};(TestSessions(s.clone()),routes().with_state(s))}
 async fn call(a:&Router,method:Method,path:&str,key:Option<&str>,body:serde_json::Value,extra:Option<(&str,&str)>)->(StatusCode,serde_json::Value){
 let mut r=Request::builder().method(method).uri(path);if let Some(k)=key{r=r.header("x-access-key",k);}if let Some((k,v))=extra{r=r.header(k,v);}
 let res=a.clone().oneshot(r.header("content-type","application/json").body(Body::from(body.to_string())).unwrap()).await.unwrap();
 let status=res.status();let bytes=to_bytes(res.into_body(),4096).await.unwrap();(status,serde_json::from_slice(&bytes).unwrap_or_default())}
 async fn open_mail(s:&AppState,a:&Router,id:&str,key:&str)->(String,String){
 s.sessions.get_or_create(id).unwrap();let(status,b)=call(a,Method::POST,"/api/shared-pty/open",Some(key),json!({"target":{"type":"local","session_id":id}}),None).await;assert_eq!(status,StatusCode::OK,"{b}; target still live={}; worker groups={}",s.sessions.contains_id(id),s.sessions.active_workers());
 let id=b["id"].as_str().unwrap().to_owned();let t=b["token"].as_str().unwrap().to_owned();assert!(is_hex(&id,32)&&is_hex(&t,64));(format!("/api/shared-pty/{id}"),t)}
 async fn poll(a:&Router,id:&str,t:&str)->(StatusCode,serde_json::Value){call(a,Method::POST,&format!("{id}/take"),None,json!({"token":t}),None).await}
 async fn send(a:&Router,id:&str,key:Option<&str>)->StatusCode{call(a,Method::POST,&format!("{id}/offer"),key,json!({"actions":["cwd","system"],"confirmed":true}),None).await.0}
 #[tokio::test]async fn one_shot_requires_matching_token_authenticated_offer_and_ready(){
 let(s,a)=fixture();let(id,t)=open_mail(&s,&a,"mail-one",KEY).await;
 assert_eq!(send(&a,&id,Some(KEY)).await,StatusCode::NOT_FOUND);
 assert_eq!(poll(&a,&id,&t).await,(StatusCode::OK,json!({"actions":[]})));
 for extra in [("origin","https://wink.test"),("cookie","x=y"),("referer","https://wink.test"),("x-access-key",KEY)]{assert_eq!(call(&a,Method::POST,&format!("{id}/take"),None,json!({"token":t}),Some(extra)).await.0,StatusCode::NOT_FOUND);}
 assert_eq!(poll(&a,&id,&"0".repeat(64)).await.0,StatusCode::NOT_FOUND);
 for bad in [json!({"actions":["cwd","cwd"],"confirmed":true}),json!({"actions":["cwd"],"confirmed":false}),json!({"actions":[],"confirmed":true})]{assert_eq!(call(&a,Method::POST,&format!("{id}/offer"),Some(KEY),bad,None).await.0,StatusCode::BAD_REQUEST);}
 assert_eq!(send(&a,&id,None).await,StatusCode::NOT_FOUND);assert_eq!(send(&a,&id,Some(KEY)).await,StatusCode::OK);assert_eq!(send(&a,&id,Some(KEY)).await,StatusCode::CONFLICT);
 let(x,y)=tokio::join!(poll(&a,&id,&t),poll(&a,&id,&t));assert_eq!([x.0,y.0].iter().filter(|&&s|s==StatusCode::OK).count(),1);
 assert_eq!(if x.0==StatusCode::OK{x.1}else{y.1},json!({"actions":["cwd","system"]}));assert_eq!(poll(&a,&id,&t).await.0,StatusCode::NOT_FOUND);}
 #[tokio::test]async fn distinct_target_replacement_and_revoke(){
 let(s,a)=fixture();let(i,t)=open_mail(&s,&a,"mail-a",KEY).await;let(j,u)=open_mail(&s,&a,"mail-b",KEY).await;let(k,v)=open_mail(&s,&a,"mail-a",KEY).await;
 assert_eq!(poll(&a,&i,&t).await.0,StatusCode::NOT_FOUND);assert_eq!(poll(&a,&k,&v).await.0,StatusCode::OK);assert_eq!(send(&a,&k,Some(KEY)).await,StatusCode::OK);
 assert_eq!(poll(&a,&j,&v).await.0,StatusCode::NOT_FOUND);assert_eq!(poll(&a,&j,&u).await.1,json!({"actions":[]}));
 assert_eq!(call(&a,Method::DELETE,&k,Some(KEY),json!(null),None).await.0,StatusCode::NO_CONTENT);assert_eq!(poll(&a,&k,&v).await.0,StatusCode::NOT_FOUND);}
 #[tokio::test]async fn expired_credential_not_replaced_by_same_owner(){
 let(s,a)=fixture();let(old,_)=s.store.web_sessions.create(hash(KEY),false).unwrap();let(new,_)=s.store.web_sessions.create(hash(KEY),false).unwrap();let(i,t)=open_mail(&s,&a,"mail-session",&old).await;
 assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);assert_eq!(send(&a,&i,Some(&new)).await,StatusCode::NOT_FOUND);assert_eq!(send(&a,&i,Some(&old)).await,StatusCode::OK);s.store.web_sessions.revoke(&hash(&old));assert_eq!(poll(&a,&i,&t).await.0,StatusCode::NOT_FOUND);}
 #[tokio::test]async fn executable_actions_require_one_manual_confirmed_allowlisted_id(){
 let(s,a)=fixture();
 let(i,t)=open_mail(&s,&a,"one-tool-gate",KEY).await;
 assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);
 let url=format!("{i}/offer");
 for bad in [
  json!({"actions":["docker_ps"],"confirmed":true,"automatic":true}),
  json!({"actions":["docker_ps"],"confirmed":true}),
  json!({"actions":["mkdir:Safe"],"confirmed":true}),
  json!({"actions":["docker_ps_all"],"confirmed":true,"automatic":true}),
  json!({"actions":["docker_stats"],"confirmed":true,"automatic":true}),
  json!({"actions":["list_here"],"confirmed":true,"automatic":true}),
  json!({"actions":["mkdir:Safe"],"confirmed":true,"automatic":true}),
  json!({"actions":["list_dir:Safe"],"confirmed":true,"automatic":true}),
  json!({"actions":["docker_logs:abcdef123456"],"confirmed":true,"automatic":true}),
  json!({"actions":["mkdir:Safe","utc"],"confirmed":true,"automatic":false}),
  json!({"actions":["docker_ps","cwd"],"confirmed":true,"automatic":false}),
  json!({"actions":["docker_ps","docker_stats"],"confirmed":true,"automatic":false}),
  json!({"actions":["docker_ps"],"confirmed":false,"automatic":false}),
 ]{assert_eq!(call(&a,Method::POST,&url,Some(KEY),bad,None).await.0,StatusCode::BAD_REQUEST);}
 for malformed in [
  json!({"actions":["docker ps; ls"],"confirmed":true,"automatic":false}),
  json!({"actions":["mkdir:../evil"],"confirmed":true}),
  json!({"actions":["mkdir:--help"],"confirmed":true}),
  json!({"actions":["mkdir:a/b"],"confirmed":true}),
  json!({"actions":["mkdir:abc;touch"],"confirmed":true}),
  json!({"actions":["mkdir:a b"],"confirmed":true}),
  json!({"actions":["mkdir:é"],"confirmed":true}),
  json!({"actions":[format!("mkdir:{}", "a".repeat(49))],"confirmed":true}),
  json!({"actions":["list_dir:."],"confirmed":true}),
  json!({"actions":["list_dir:a:b"],"confirmed":true}),
  json!({"actions":["docker_logs:deadbeef"],"confirmed":true}),
  json!({"actions":["docker_logs:abcdefABCDEF"],"confirmed":true}),
  json!({"actions":["docker_ps"],"confirmed":true,"automatic":false,"args":["--all"]}),
  json!({"actions":["docker_ps"],"confirmed":true,"automatic":"false"}),
 ]{assert_eq!(call(&a,Method::POST,&url,Some(KEY),malformed,None).await.0,StatusCode::UNPROCESSABLE_ENTITY);}
 for (n,id) in ["docker_ps","docker_ps_all","docker_stats","list_here","mkdir:Safe1_dir-2.txt","list_dir:Dir1","docker_logs:abcdef123456"].into_iter().enumerate(){
  let terminal_id=format!("tool-{n}");
  let(i,t)=open_mail(&s,&a,&terminal_id,KEY).await;
  assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);
  let url=format!("{i}/offer");
  let payload=json!({"actions":[id],"confirmed":true,"automatic":false});
  assert_eq!(call(&a,Method::POST,&url,Some(KEY),payload,None).await.0,StatusCode::OK);
  assert_eq!(poll(&a,&i,&t).await,(StatusCode::OK,json!({"actions":[id]})));
  assert_eq!(poll(&a,&i,&t).await.0,StatusCode::NOT_FOUND);
  let check=format!("{i}/check");
  assert_eq!(call(&a,Method::POST,&check,None,json!({"token":t}),None).await,(StatusCode::OK,json!({"active":true})));
  assert_eq!(call(&a,Method::POST,&check,None,json!({"token":"0".repeat(64)}),None).await.0,StatusCode::NOT_FOUND);
  assert_eq!(call(&a,Method::DELETE,&i,Some(KEY),json!(null),None).await.0,StatusCode::NO_CONTENT);
  assert_eq!(call(&a,Method::POST,&check,None,json!({"token":t}),None).await.0,StatusCode::NOT_FOUND);
  assert!(s.sessions.close(&terminal_id).unwrap());
 }
 let(i,t)=open_mail(&s,&a,"auto-diag-gate",KEY).await;
 assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);
 assert_eq!(call(&a,Method::POST,&format!("{i}/offer"),Some(KEY),json!({"actions":["cwd","system","utc"],"confirmed":true,"automatic":true}),None).await.0,StatusCode::OK);
 assert_eq!(poll(&a,&i,&t).await,(StatusCode::OK,json!({"actions":["cwd","system","utc"]})));
 }
 #[tokio::test]async fn consumed_lease_cannot_outlive_revoke_or_target_close(){
 let(s,a)=fixture();
 let(old,_)=s.store.web_sessions.create(hash(KEY),false).unwrap();
 let(i,t)=open_mail(&s,&a,"consumed-lease",&old).await;
 let check=format!("{i}/check");
 assert_eq!(call(&a,Method::POST,&check,None,json!({"token":t}),None).await.0,StatusCode::NOT_FOUND);
 assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);
 assert_eq!(send(&a,&i,Some(&old)).await,StatusCode::OK);
 assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);
 assert_eq!(call(&a,Method::POST,&check,None,json!({"token":t}),Some(("origin","https://wink.test"))).await.0,StatusCode::NOT_FOUND);
 assert_eq!(call(&a,Method::POST,&check,None,json!({"token":t}),None).await.0,StatusCode::OK);
 s.store.web_sessions.revoke(&hash(&old));
 assert_eq!(call(&a,Method::POST,&check,None,json!({"token":t}),None).await.0,StatusCode::NOT_FOUND);
 let(i,t)=open_mail(&s,&a,"consumed-target",KEY).await;
 assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);
 assert_eq!(send(&a,&i,Some(KEY)).await,StatusCode::OK);
 assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);
 s.sessions.close("consumed-target").unwrap();
 s.sessions.get_or_create("consumed-target").unwrap();
 assert_eq!(call(&a,Method::POST,&format!("{i}/check"),None,json!({"token":t}),None).await.0,StatusCode::NOT_FOUND);
 }
 #[tokio::test]async fn stale_target_fails_closed(){
 let(s,a)=fixture();let(i,t)=open_mail(&s,&a,"mail-stale",KEY).await;assert_eq!(poll(&a,&i,&t).await.0,StatusCode::OK);s.sessions.close("mail-stale").unwrap();s.sessions.get_or_create("mail-stale").unwrap();assert_eq!(send(&a,&i,Some(KEY)).await,StatusCode::NOT_FOUND);assert_eq!(poll(&a,&i,&t).await.0,StatusCode::NOT_FOUND);}
}
