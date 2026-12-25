#!/usr/bin/env python3
"""Exercise the generated command under actual disposable POSIX PTYs."""
import base64, errno, http.server, json, os, pathlib, pty, select, signal, subprocess, tempfile, termios, threading, time, unittest
ROOT = pathlib.Path(__file__).resolve().parents[1]
ID, TOKEN, NONCE = "1"*32, "2"*64, "3"*32
def marker(kind):
    return ("\x1b]777;winkterm-shared;"+kind+";"+NONCE).encode()
READY, DONE, RESULT = marker("ready")+b"\x07", marker("done")+b"\x07", marker("result")+b";"
def command(base, ident=ID, token=TOKEN, nonce=NONCE):
    return subprocess.check_output(["node","--input-type=module","-e",
        'import {helperCommand} from "./frontend/src/lib/sharedHelper.mjs";process.stdout.write(helperCommand(...process.argv.slice(1)))',
        base,ident,token,nonce],cwd=ROOT,text=True,stderr=subprocess.DEVNULL)
class Box:
    def __init__(self, actions, delay, status):
        self.reqs=[]; self.taking=threading.Event()
        outer=self
        class H(http.server.BaseHTTPRequestHandler):
            def log_message(self,*_): pass
            def do_POST(self):
                body=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                outer.reqs.append((self.path,dict(self.headers),body))
                first=len(outer.reqs)==1
                if not first:
                    outer.taking.set()
                    time.sleep(delay)
                data=json.dumps({"actions":[] if first else actions}).encode()
                self.send_response(200 if first else status)
                self.send_header("Content-Type","application/json")
                self.send_header("Content-Length",str(len(data)));self.end_headers()
                try:self.wfile.write(data)
                except OSError:pass
        self.server=http.server.ThreadingHTTPServer(("127.0.0.1",0),H)
        self.base="http://127.0.0.1:"+str(self.server.server_port)
    def start(self):
        self.thread=threading.Thread(target=self.server.serve_forever,daemon=True);self.thread.start()
    def close(self):
        self.server.shutdown();self.server.server_close();self.thread.join()
class Term:
    def __init__(self,box,cwd):
        cmd=command(box.base);self.pid,self.fd=pty.fork()
        if self.pid==0:
            os.chdir(cwd)
            os.execl("/bin/sh","sh","-c","exec "+cmd)
        self.data=b"";self.box=box;box.start()
    def until(self,marker,timeout=5):
        until=time.monotonic()+timeout
        while marker not in self.data and time.monotonic()<until:
            if not select.select([self.fd],[],[],.1)[0]:continue
            try:x=os.read(self.fd,8192)
            except OSError as e:
                if e.errno==errno.EIO:break
                raise
            if not x:break
            self.data+=x
        assert marker in self.data, repr(self.data)
    def auth(self):
        self.until(b"WinkTerm one-time token (hidden):")
        os.write(self.fd,TOKEN.encode()+b"\r");self.until(READY)
    def done(self):
        self.until(DONE)
        assert TOKEN.encode() not in self.data
        # Kernel still reports the restored master-side terminal attributes.
        self.assert_normal()
    def assert_normal(self):
        mode=termios.tcgetattr(self.fd)
        assert mode[3]&termios.ICANON and mode[3]&termios.ECHO,repr(mode)
    def close(self):
        try:os.kill(self.pid,signal.SIGKILL)
        except ProcessLookupError:pass
        os.waitpid(self.pid,0);os.close(self.fd);self.box.close()
@unittest.skipUnless(os.name=="posix","requires POSIX tty")
class TestHelper(unittest.TestCase):
    def terminal(self,actions,delay=0,status=200,cwd=ROOT):
        t=Term(Box(actions,delay,status),cwd);self.addCleanup(t.close);return t
    def test_scope(self):
        self.assertNotIn(TOKEN,command("http://127.0.0.1:8080"))
        for base in ("http://localhost:8080","https://127.0.0.1:8080","http://127.0.0.1:99999","http://127.0.0.1:8080/path"):
            with self.assertRaises(subprocess.CalledProcessError):command(base)
        with self.assertRaises(subprocess.CalledProcessError):command("http://127.0.0.1:8080","';exit")
    def test_cwd_output_clean_and_one_batch(self):
        with tempfile.TemporaryDirectory() as folder:
            path=pathlib.Path(folder,"chosen\x1b]777;malicious");path.mkdir()
            t=self.terminal(["cwd","system","utc"],cwd=path);t.auth();t.done()
            self.assertEqual(len(t.box.reqs),2)
            for p,h,b in t.box.reqs:
                self.assertEqual(p,"/api/shared-pty/"+ID+"/take");self.assertEqual(b,{"token":TOKEN})
                self.assertFalse({"cookie","origin","referer","authorization"}&set(k.lower() for k in h))
            value=base64.b64decode(t.data.split(RESULT,1)[1].split(b"\x07",1)[0],validate=True)
            self.assertLessEqual(len(value),4096);self.assertIn(folder.encode(),value)
            self.assertIn(b"chosen",value);self.assertNotIn(b"\x1b",value)
            self.assertNotIn(b"\x1b]777;malicious",t.data)
    def test_invalid_batch(self):
        t=self.terminal(["cwd","touch /tmp/winkterm-never-run"]);t.auth();t.done()
        self.assertNotIn(RESULT,t.data);self.assertNotIn(str(ROOT).encode(),t.data)
    def test_inflight_user_input(self):
        t=self.terminal(["cwd"],delay=.4);t.auth();self.assertTrue(t.box.taking.wait(4))
        os.write(t.fd,b"x");t.done();self.assertNotIn(RESULT,t.data)
    def test_interrupt(self):
        t=self.terminal(["cwd"]);t.auth();os.kill(t.pid,signal.SIGINT);t.done();self.assertNotIn(RESULT,t.data)
    def test_suspend(self):
        t=self.terminal(["cwd"]);t.auth();os.kill(t.pid,signal.SIGTSTP);t.done();self.assertNotIn(RESULT,t.data)
    def test_revoked(self):
        t=self.terminal(["cwd"],status=404);t.auth();t.done();self.assertNotIn(RESULT,t.data)
    def test_no_tty(self):
        out=subprocess.run(["/bin/sh","-c",command("http://127.0.0.1:8080")],stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=3)
        self.assertNotIn(READY,out.stdout);self.assertNotEqual(out.returncode,0)
if __name__=="__main__":unittest.main(verbosity=2)
