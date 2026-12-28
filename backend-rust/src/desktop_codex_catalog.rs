//! Native Windows metadata-only Codex catalog. It uses the same restricted,
//! account-bound app-server as isolated Chat, never starts a thread or a turn.
use super::{bind_account, Binding, Wire};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite};

async fn exchange<I: AsyncWrite + Unpin, O: AsyncRead + Unpin>(
    input: I, output: O, binding: &Binding,
) -> super::R<Value> {
    let mut wire = Wire::new(input, output);
    wire.send(json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"winkterm_chat","title":"WinkTerm Chat","version":"1.0"},
        "capabilities":{"experimentalApi":true,"explicitGatewayOauth":true}
    }})).await?;
    wire.response(1,None,false).await?;
    wire.send(json!({"method":"initialized"})).await?;
    // This is an account check, not a sign-in or token-refresh request.
    wire.send(json!({"id":2,"method":"account/read","params":{"refreshToken":false}})).await?;
    let account=wire.response(2,None,false).await?;
    if account["account"]["type"]!="chatgpt" || account["requiresOpenaiAuth"]!=true {
        return Err("login_required");
    }
    bind_account(&account,binding)?;
    drop(account);
    wire.send(json!({"id":3,"method":"model/list","params":{"limit":100,"includeHidden":false}})).await?;
    wire.response(3,None,true).await
}

#[cfg(windows)]
pub(crate) async fn windows_process(
    mut child: crate::ai_windows_exec::WindowsCodexChild,
    binding: Binding,
    cancelled: impl std::future::Future<Output=()>,
) -> super::R<Value> {
    use tokio::io::AsyncReadExt;
    let result=match child.take_pipes() {
        Some((i,o,stderr))=>tokio::select!{biased;
            _=cancelled=>Err("cancelled"),
            err=async move {
                let limit=super::super::MAX_PIPE_BYTES as u64;
                let n=tokio::io::copy(&mut stderr.take(limit+1),&mut tokio::io::sink()).await.map_err(|_|"failed")?;
                if n>limit{return Err("failed")}
                std::future::pending::<super::R<Value>>().await
            }=>err,
            r=tokio::time::timeout(std::time::Duration::from_secs(15),exchange(i,o,&binding))=>r.unwrap_or(Err("timeout")),
        },
        None=>Err("failed"),
    };
    if child.cleanup().await.is_err(){Err("cleanup_failed")}else{result}
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt,AsyncWriteExt,BufReader};

    async fn replay(account:Value, response:Value, binding:Binding)
        -> (super::super::R<Value>,Vec<String>) {
        let (write_ours,read_peer)=tokio::io::duplex(32768);
        let (mut write_peer,read_ours)=tokio::io::duplex(32768);
        for frame in [json!({"id":1,"result":{}}),account,response] {
            let mut line=serde_json::to_vec(&frame).unwrap();line.push(b'\n');
            write_peer.write_all(&line).await.unwrap();
        }
        drop(write_peer);
        let result=exchange(write_ours,read_ours,&binding).await;
        let mut lines=BufReader::new(read_peer).lines();let mut methods=Vec::new();
        while let Some(line)=lines.next_line().await.unwrap() {
            let msg:Value=serde_json::from_str(&line).unwrap();
            if msg["method"]=="account/read"{assert_eq!(msg["params"]["refreshToken"],false);}
            if msg["method"]=="model/list"{assert_eq!(msg["params"],json!({"limit":100,"includeHidden":false}));}
            methods.push(msg["method"].as_str().unwrap().to_string());
        }
        (result,methods)
    }
    fn account(email:Option<&str>)->Value{
        json!({"id":2,"result":{"account":email.map(|e|json!({"type":"chatgpt","email":e})),"requiresOpenaiAuth":true}})
    }
    #[tokio::test]
    async fn bounded_catalog_performs_only_metadata_rpc_and_checks_identity(){
        let binding=Binding::default();
        let body=json!({"id":3,"result":{"data":[{"model":"fixture","hidden":false,"isDefault":true}]}});
        let (result,methods)=replay(account(Some("synthetic@invalid")),body.clone(),binding.clone()).await;
        assert_eq!(result.unwrap(),body["result"]);
        assert_eq!(methods,["initialize","initialized","account/read","model/list"]);
        for a in [account(None),account(Some("different@invalid"))]{
            let (r,m)=replay(a,body.clone(),binding.clone()).await;
            assert!(r.is_err());assert_eq!(m,["initialize","initialized","account/read"]);
        }
        let (r,m)=replay(account(Some("synthetic@invalid")),
            json!({"method":"account/updated","params":{}}),binding).await;
        assert_eq!(r,Err("changed"));assert_eq!(m,["initialize","initialized","account/read","model/list"]);
    }
}
