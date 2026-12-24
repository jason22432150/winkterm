"""Disposable PTY environment regression. Reports only synthetic status markers."""
import json, os, secrets, socket, subprocess, sys, tempfile, time
from pathlib import Path
from ws_live import http, issue, upgrade, send_frame, send_control, recv_frame

def main(binary):
    if os.name=="nt":
        raise SystemExit("This positive live regression uses /bin/sh; run native Windows acceptance separately")
    token=secrets.token_hex(32)
    with tempfile.TemporaryDirectory(prefix="winkterm-pty-env-") as tmp:
        with socket.socket() as probe:
            probe.bind(("127.0.0.1",0));port=probe.getsockname()[1]
        env={k:v for k,v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
        env.update(HOME=tmp,SHELL="/bin/sh",WINKTERM_BIND=f"127.0.0.1:{port}",
            WINKTERM_DB_PATH=str(Path(tmp)/"test.sqlite3"),WINKTERM_WEB_ACCESS_KEY=token,
            WINKTERM_TEST_SERVICE_SECRET="synthetic",OPENAI_API_KEY="synthetic",
            ANTHROPIC_API_KEY="synthetic",WINKTERM_USER_FIXTURE="synthetic",
            APP_VISIBLE_TEST_FIXTURE="preserved")
        proc=subprocess.Popen([binary],env=env,cwd=tmp,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            for _ in range(100):
                if proc.poll() is not None:raise RuntimeError("Fixture exited")
                try:
                    if http(port,"/health")["engine"]=="rust":break
                except OSError:pass
                time.sleep(.1)
            else:raise RuntimeError("Readiness timeout")
            sid="env-fixture"
            status,term=upgrade(port,issue(port,token,sid),session=sid)
            assert status==101
            try:
                payload=(b'if [ -z "${WINKTERM_WEB_ACCESS_KEY+x}${WINKTERM_TEST_SERVICE_SECRET+x}'
                         b'${WINKTERM_USER_FIXTURE+x}${OPENAI_API_KEY+x}${ANTHROPIC_API_KEY+x}" ] '
                         b'&& [ "$APP_VISIBLE_TEST_FIXTURE" = preserved ]; then '
                         b"printf '%s%s\\n' 'PTY_ENV_' 'SAFE'; else printf '%s%s\\n' 'PTY_ENV_' 'LEAK'; fi\r")
                assert b"PTY_ENV_SAFE" not in payload and b"PTY_ENV_LEAK" not in payload
                send_frame(term,1,payload)
                received=bytearray();deadline=time.monotonic()+15
                while b"PTY_ENV_SAFE" not in received and b"PTY_ENV_LEAK" not in received:
                    opcode,data=recv_frame(term,deadline)
                    assert opcode!=8
                    if opcode==9:send_control(term,10,data)
                    if opcode==1:received.extend(data);assert len(received)<1024*1024
                assert b"PTY_ENV_SAFE" in received and b"PTY_ENV_LEAK" not in received, "Backend secrets inherited by interactive PTY"
                print("PASS: PTY excludes service/provider credentials and preserves ordinary environment")
            finally:
                term.close();assert http(port,"/api/sessions/"+sid,token,method="DELETE")["ok"]
        finally:
            proc.terminate()
            try:proc.wait(timeout=5)
            except subprocess.TimeoutExpired:proc.kill();proc.wait()
if __name__=="__main__":main(str(Path(sys.argv[1]).resolve()))
