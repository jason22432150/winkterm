#!/usr/bin/env python3
"""Exercise the generated command under actual disposable POSIX PTYs."""
import base64, errno, fcntl, hashlib, struct, http.server, json, os, pathlib, pty, select, signal, subprocess, tempfile, termios, threading, time, unittest
ROOT = pathlib.Path(__file__).resolve().parents[1]
ID, TOKEN, NONCE = "1"*32, "2"*64, "3"*32
def marker(kind):
    return ("\x1b]777;winkterm-shared;"+kind+";"+NONCE).encode()
# A remapped cloud root filesystem may expose OS files as nobody rather than
# UID 0. Never weaken the generated production command; test its refusal
# separately, then change only the test copy's ownership expectation in
# this specific fixture to exercise the real subprocess/PTY behavior.
ROOT_OWNED = os.stat("/").st_uid == os.stat("/bin/ls").st_uid == 0
REMAPPED = os.stat("/bin/ls").st_uid == 65534 and os.stat("/").st_uid == os.getuid()
PROMPT, READY, DONE, RESULT = marker("prompt")+b"\x07", marker("ready")+b"\x07", marker("done")+b"\x07", marker("result")+b";"
SOURCE = (ROOT/"backend-rust/src/shared_pty_helper.py").read_bytes()
SOURCE_DIGEST = hashlib.sha256(SOURCE).hexdigest()
def command(base, ident=ID, token=TOKEN, nonce=NONCE):
    return subprocess.check_output(["node","--input-type=module","-e",
        'import {helperCommand} from "./frontend/src/lib/sharedHelper.mjs";process.stdout.write(helperCommand(...process.argv.slice(1)))',
        base,ident,token,nonce],cwd=ROOT,text=True,stderr=subprocess.DEVNULL)
class Box:
    def __init__(self, actions, delay, status, revoke_after=None):
        self.reqs=[]; self.taking=threading.Event();self.checks=0
        self.source=SOURCE;self.bootstrap_status=200;self.downloads=[]
        outer=self
        class H(http.server.BaseHTTPRequestHandler):
            def log_message(self,*_): pass
            def do_GET(self):
                outer.downloads.append(self.path)
                self.send_response(outer.bootstrap_status);self.send_header("Content-Length",str(len(outer.source)));self.end_headers();self.wfile.write(outer.source)
            def do_POST(self):
                body=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                outer.reqs.append((self.path,dict(self.headers),body))
                if self.path.endswith("/check"):
                    outer.checks+=1
                    active=revoke_after is None or outer.checks <= revoke_after
                    data=b'{"active":true}' if active else b'{}'
                    self.send_response(200 if active else 404);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(data)));self.end_headers();self.wfile.write(data);return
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
    def __init__(self,box,cwd,fixture_owner=False,fixture_slow=False,shell=None):
        cmd=command(box.base)
        source=box.source.decode("utf-8")
        if fixture_owner:
            assert REMAPPED, "fixture ownership override is only for a remapped disposable cloud"
            old="meta.st_uid != 0 or meta.st_mode & 0o022"
            assert source.count(old)==1
            source=source.replace(old,"meta.st_uid not in (0,65534,"+str(os.getuid())+") or meta.st_mode & 0o022")
        if fixture_slow:
            assert "return [trusted_exe" in source
            needle='"-la", "."'
            assert source.count(needle)==1
            # Only this generated test copy runs a fixed slow fixture child.
            # Shell quotation remains unchanged; no arbitrary test command.
            source=source.replace('trusted_exe(("/bin/ls","/usr/bin/ls")), "-la", "."','"/bin/sleep","30"')
            needle='signal.pthread_sigmask(signal.SIG_SETMASK,oldmask)\n        while True:'
            assert source.count(needle)==1
            source=source.replace(needle,'signal.pthread_sigmask(signal.SIG_SETMASK,oldmask)\n        print("TEST_CHILD_PID:"+str(proc.pid),flush=True)\n        while True:')
        if fixture_owner or fixture_slow:
            box.source=source.encode("utf-8")
            assert cmd.count(SOURCE_DIGEST)==1
            cmd=cmd.replace(SOURCE_DIGEST,hashlib.sha256(box.source).hexdigest())
        self.pid,self.fd=pty.fork()
        if self.pid==0:
            os.chdir(cwd)
            if shell:
                fcntl.ioctl(0,termios.TIOCSWINSZ,struct.pack("HHHH",24,80,0,0))
                os.environ.update(PS1="WT-FIXTURE> ",PS2="WT-CONT> ",TERM="xterm",HOME=str(cwd),ZDOTDIR=str(cwd))
                os.execl(*shell)
            os.execl("/bin/sh","sh","-c","exec "+cmd)
        self.data=b"";self.box=box;box.start()
        if shell:
            self.until(b"WT-FIXTURE> ")
            self.data=b""
            os.write(self.fd,cmd.encode("ascii")+b"\r")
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
        self.until(PROMPT)
        self.until(b"WinkTerm one-time token (hidden):")
        self.assert_hidden()
        os.write(self.fd,TOKEN.encode()+b"\r");self.until(READY)
    def assert_hidden(self):
        assert not (termios.tcgetattr(self.fd)[3] & (termios.ECHO | termios.ICANON)), "unsafe token prompt"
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
    def terminal(self,actions,delay=0,status=200,cwd=ROOT,fixture_exec=False,fixture_slow=False,revoke_after=None):
        t=Term(Box(actions,delay,status,revoke_after),cwd,fixture_exec and REMAPPED,fixture_slow);self.addCleanup(t.close);return t
    @unittest.skipUnless(REMAPPED,"only remapped cloud owner fixture")
    def test_untrusted_production_executable_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            t=self.terminal(["list_here"],cwd=folder);t.auth();t.done()
            self.assertNotIn(RESULT,t.data)
    def test_interactive_bootstrap_short_at_80_columns(self):
        # The exact clipboard command must not contain its own hidden prompt.
        # macOS canonical buffers/readline can corrupt a giant pasted script.
        cmd=command("http://127.0.0.1:8080")
        self.assertNotIn("WinkTerm one-time token (hidden):",cmd)
        self.assertNotIn("\n",cmd)
        self.assertLessEqual(len(cmd.encode()),768)
        self.assertIn(SOURCE_DIGEST,cmd)
    def test_real_interactive_shell_80_columns(self):
        for exe,args in (("/bin/bash",("bash","--noprofile","--norc","-i")),("/bin/sh",("sh","-i")),("/bin/zsh",("zsh","-f","-i"))):
            if not os.path.exists(exe):continue
            with self.subTest(shell=exe), tempfile.TemporaryDirectory() as cwd:
                t=Term(Box(["cwd"],0,200),cwd,shell=(exe,*args))
                try:
                    t.auth();t.until(DONE)
                    self.assertNotIn(TOKEN.encode(),t.data)
                    self.assertEqual(t.box.downloads,["/api/shared-pty/bootstrap"])
                    packet=base64.b64decode(t.data.split(RESULT,1)[1].split(b"\x07",1)[0])
                    self.assertIn(os.path.realpath(cwd).encode(),packet)
                    t.data=t.data.split(DONE,1)[1]
                    t.until(b"WT-FIXTURE> ")
                finally:t.close()
    def test_unverified_download_never_executes_or_prompts(self):
        for content,status in ((b'print("TAMPER_EXECUTED",flush=True)',200),(SOURCE,302),(b"x"*16385,200)):
            with self.subTest(status=status,size=len(content)):
                box=Box([],0,200);box.source=content;box.bootstrap_status=status
                t=Term(box,ROOT)
                try:
                    t.until(b"WinkTerm: helper verification failed; do not enter token")
                    self.assertNotIn(b"TAMPER_EXECUTED",t.data)
                    self.assertNotIn(PROMPT,t.data)
                    self.assertEqual(box.reqs,[])
                    t.assert_normal()
                finally:t.close()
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
    @unittest.skipUnless(ROOT_OWNED or REMAPPED,"requires root-owned tools or isolated cloud fixture")
    def test_list_here_exact_directory(self):
        with tempfile.TemporaryDirectory() as folder:
            pathlib.Path(folder,"actual-file").write_text("secret content not read")
            pathlib.Path(folder,"name\x1b]777;bad-marker").touch()
            t=self.terminal(["list_here"],cwd=folder,fixture_exec=True);t.auth();t.done()
            packet=base64.b64decode(t.data.split(RESULT,1)[1].split(b"\x07",1)[0])
            self.assertIn(("$ "+os.path.realpath("/bin/ls")+" -la .").encode(),packet)
            self.assertIn(b"actual-file",packet)
            self.assertNotIn(b"secret content not read",packet)
            self.assertNotIn(b"\x1b",packet)
            self.assertNotIn(b"\x1b]777;bad-marker",t.data)
    def test_mkdir_single_child_and_no_overwrite(self):
        with tempfile.TemporaryDirectory() as folder:
            path=pathlib.Path(folder)
            t=self.terminal(["mkdir:example"],cwd=folder);t.auth();t.done()
            self.assertTrue((path/"example").is_dir())
            (path/"example"/"retain").write_text("untouched")
            t2=self.terminal(["mkdir:example"],cwd=folder);t2.auth();t2.done()
            self.assertEqual((path/"example"/"retain").read_text(),"untouched")
    def test_mkdir_no_cross_directory_or_mixed_batch(self):
        with tempfile.TemporaryDirectory() as folder:
            for actions in (["mkdir:../escaped"],["mkdir:foo;echo"],["cwd","mkdir:wrong"],["mkdir:-bad"],["list_dir:/tmp"],["docker_logs:not-hex"]):
                t=self.terminal(actions,cwd=folder);t.auth();t.done()
                self.assertNotIn(RESULT,t.data)
            self.assertEqual(list(pathlib.Path(folder).iterdir()),[])
    def test_list_directory_reject_symlink(self):
        with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as other:
            pathlib.Path(other,"not-in-selected-cwd").touch()
            pathlib.Path(folder,"escape").symlink_to(other,target_is_directory=True)
            t=self.terminal(["list_dir:escape"],cwd=folder);t.auth();t.done()
            self.assertNotIn(b"not-in-selected-cwd",t.data)
    def test_pending_input_prevents_mkdir(self):
        with tempfile.TemporaryDirectory() as folder:
            t=self.terminal(["mkdir:do-not-create"],delay=.4,cwd=folder);t.auth()
            self.assertTrue(t.box.taking.wait(4));os.write(t.fd,b"x");t.done()
            self.assertFalse(pathlib.Path(folder,"do-not-create").exists())
    def test_revoked_before_launch_prevents_mkdir(self):
        with tempfile.TemporaryDirectory() as folder:
            t=self.terminal(["mkdir:blocked"],cwd=folder,revoke_after=0)
            t.auth();t.done()
            self.assertFalse(pathlib.Path(folder,"blocked").exists())
            self.assertNotIn(RESULT,t.data)
    def test_running_child_cancelled_and_reaped(self):
        t=self.terminal(["list_here"],fixture_slow=True);t.auth();t.until(b"TEST_CHILD_PID:")
        t.until(b"TEST_CHILD_PID:");os.write(t.fd,b"x");t.done()
        pid=int(t.data.split(b"TEST_CHILD_PID:",1)[1].splitlines()[0])
        with self.assertRaises(ProcessLookupError):os.kill(pid,0)
        self.assertNotIn(RESULT,t.data)
    def test_running_child_revoked_and_reaped(self):
        t=self.terminal(["list_here"],fixture_slow=True,revoke_after=1);t.auth();t.done()
        pid=int(t.data.split(b"TEST_CHILD_PID:",1)[1].splitlines()[0])
        with self.assertRaises(ProcessLookupError):os.kill(pid,0)
        self.assertNotIn(RESULT,t.data)
        self.assertGreaterEqual(t.box.checks,2)
    def test_no_tty(self):
        box=Box([],0,200);box.start()
        try:
            out=subprocess.run(["/bin/sh","-c",command(box.base)],stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=5)
            self.assertIn(b"use the selected foreground POSIX terminal",out.stderr)
            self.assertNotIn(PROMPT,out.stdout);self.assertNotIn(READY,out.stdout);self.assertNotEqual(out.returncode,0)
            self.assertEqual(box.reqs,[])
        finally:box.close()
if __name__=="__main__":unittest.main(verbosity=2)
