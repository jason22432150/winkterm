//! Narrow native host browser broker. The host has the normal user's desktop
//! context, whereas the sidecar and its isolated CLI retain their private HOME.
#[path = "../../../backend-rust/src/desktop_browser_url.rs"]
mod url;
use serde_json::{json,Value};
use std::{
    io::{BufRead,Read},
};

const MAX_FRAME:usize=9000;

fn parse_request(frame:&[u8])->Option<(String,String)> {
    let v:Value=serde_json::from_slice(frame).ok()?;
    if v.as_object()?.len()!=3 || v["event"]!="browser-open" {return None}
    let id=v["id"].as_str()?;
    if id.len()!=36 || !id.bytes().enumerate().all(|(i,b)|if matches!(i,8|13|18|23){b==b'-'}else{b.is_ascii_hexdigit()}){return None}
    Some((id.to_owned(),v["url"].as_str()?.to_owned()))
}

pub(super) fn serve(mut input:impl BufRead,mut respond:impl FnMut(&[u8])->bool,mut open:impl FnMut(&str)->bool){
    loop {
        let mut line=Vec::new();
        let Ok(n)=(&mut input).take((MAX_FRAME+1) as u64).read_until(b'\n',&mut line) else {return};
        if n==0||line.len()>MAX_FRAME||line.last()!=Some(&b'\n'){return}
        let Some((id,target))=parse_request(&line) else{continue};
        let opened=url::valid_browser_url(&target)&&open(&target);
        let ack=json!({"event":"browser-result","id":id,"opened":opened});
        if !respond(format!("{ack}\n").as_bytes()){return}
    }
}

pub(super) fn open_default(target:&str)->bool{
    // The CLI auth challenge is passed as one argument, never as a shell line.
    // No webview IPC, no arbitrary opener, no cookies imported.
    #[cfg(any(target_os="macos",target_os="linux"))]
    {
        use std::{process::{Command,Stdio},time::{Duration,Instant}};
        #[cfg(target_os="macos")] let executable="/usr/bin/open";
        #[cfg(target_os="linux")] let executable="/usr/bin/xdg-open";
        let mut command=Command::new(executable);
        command.env_clear().env("PATH","/usr/bin:/bin");
        for key in ["HOME","USER","LANG","LC_ALL","LC_CTYPE","DISPLAY","WAYLAND_DISPLAY","XDG_RUNTIME_DIR","DBUS_SESSION_BUS_ADDRESS","XDG_CURRENT_DESKTOP","XDG_SESSION_TYPE","XDG_CONFIG_HOME","XDG_CONFIG_DIRS","XDG_DATA_HOME","XDG_DATA_DIRS","XDG_CACHE_HOME","XAUTHORITY","DESKTOP_SESSION"] {
            if let Some(value)=std::env::var_os(key){command.env(key,value);}
        }
        let Ok(mut child)=command.arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else{return false};
        let deadline=Instant::now()+Duration::from_secs(5);
        loop {
            match child.try_wait(){
                Ok(Some(status))=>return status.success(),
                Ok(None) if Instant::now()<deadline=>std::thread::sleep(Duration::from_millis(25)),
                // Some default browser handlers stay attached to the spawned
                // opener for the lifetime of the browser. The OS dispatch was
                // accepted; don't kill the user's browser to enforce a timeout.
                Ok(None)=>{std::thread::spawn(move||{let _=child.wait();});return true}
                Err(_)=>return false
            }
        }
    }
    #[cfg(windows)]
    {
        // Called inside the native desktop process, not with the sidecar's
        // replaced USERPROFILE/APPDATA. Delegate selection to the Windows shell.
        #[link(name="shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(hwnd:*mut std::ffi::c_void,op:*const u16,file:*const u16,params:*const u16,dir:*const u16,show:i32)->isize;
        }
        // Shell extensions may require an STA. This is a dedicated new host
        // thread and does not change the webview thread's COM apartment.
        #[link(name="ole32")]
        unsafe extern "system" {
            fn CoInitializeEx(reserved:*mut std::ffi::c_void, coinit:u32)->i32;
            fn CoUninitialize();
        }
        let initialized=unsafe{CoInitializeEx(std::ptr::null_mut(),0x2|0x4)};
        if initialized<0{return false}
        let verb:Vec<u16>="open".encode_utf16().chain([0]).collect();
        let file:Vec<u16>=target.encode_utf16().chain([0]).collect();
        unsafe{
            let opened=ShellExecuteW(std::ptr::null_mut(),verb.as_ptr(),file.as_ptr(),std::ptr::null(),std::ptr::null(),1)>32;
            CoUninitialize();
            opened
        }
    }
    #[cfg(not(any(windows,target_os="macos",target_os="linux")))]
    { let _=target;false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn broker_revalidates_and_acknowledges_without_opening_unsafe_destinations(){
        let id="12345678-1234-abcd-1234-123456789abc";
        let url=format!("https://cursor.com/agents/bc-{id}");
        let invalid="https://evil.invalid";
        let mut input=Vec::new();
        for target in [invalid,&url] {
            writeln!(&mut input,"{}",json!({"event":"browser-open","id":id,"url":target})).unwrap();
        }
        let mut ack=Vec::new();
        let mut opened=Vec::new();
        serve(std::io::Cursor::new(input),|b|{ack.extend_from_slice(b);true},|target|{opened.push(target.to_owned());true});
        assert_eq!(opened,vec![url]);
        let values:Vec<Value>=ack.split(|b|*b==b'\n').filter(|b|!b.is_empty()).map(|b|serde_json::from_slice(b).unwrap()).collect();
        assert_eq!(values,vec![json!({"event":"browser-result","id":id,"opened":false}),json!({"event":"browser-result","id":id,"opened":true})]);
    }
}
