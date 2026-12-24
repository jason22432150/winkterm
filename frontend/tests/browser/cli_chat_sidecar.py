"""Real exported UI + desktop-ready Rust sidecar + offline fake Codex.
Usage: CHROME_PATH=... python tests/browser/cli_chat_sidecar.py ../backend-rust/target/debug/winkterm-rust out
Requires Playwright, Chromium, Unix. No real account, external request, project, or paid model call.
"""
import json, os, secrets, select, subprocess, sys, tempfile
from pathlib import Path
from playwright.sync_api import expect, sync_playwright

def run(binary,web):
    fake_src=Path(__file__).resolve().parents[3]/"backend-rust/tests/desktop_cli_chat_live.py"
    with tempfile.TemporaryDirectory(prefix="winkterm-browser-private-") as directory:
        root=Path(directory);op=root/"operator";private=root/"isolated";private.mkdir()
        bindir=op/".local/bin";bindir.mkdir(parents=True);cli=bindir/"codex"
        cli.write_bytes(fake_src.read_bytes().replace(b"#!/usr/bin/env python3",b"#!"+os.fsencode(sys.executable),1));cli.chmod(0o700)
        scenario=bindir/"scenario";scenario.write_text("ok");log=bindir/"events"
        key=secrets.token_hex(32);env={k:os.environ[k] for k in ("PATH","LANG","LC_ALL","LC_CTYPE","TZ") if k in os.environ}
        env.update(HOME=str(private),USERPROFILE=str(private),WINKTERM_DESKTOP_OPERATOR_HOME=str(op),
            WINKTERM_DESKTOP_READY="1",WINKTERM_BIND="127.0.0.1:0",WINKTERM_STATIC_DIR=str(web),
            WINKTERM_DB_PATH=str(root/"fixture.db"),WINKTERM_WEB_ACCESS_KEY=key)
        with subprocess.Popen([binary],cwd=root,env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL) as proc:
            try:
                assert select.select([proc.stdout],[],[],30)[0], "Sidecar not ready"
                ready=json.loads(proc.stdout.readline());assert ready["event"]=="ready"
                origin=ready["origin"];assert origin.startswith("http://127.0.0.1:")
                with sync_playwright() as pw:
                    browser=pw.chromium.launch(executable_path=os.getenv("CHROME_PATH","/usr/bin/chromium"),args=["--no-sandbox","--disable-dev-shm-usage"])
                    ctx=browser.new_context(viewport={"width":1500,"height":950})
                    page=ctx.new_page();page.set_default_timeout(15000)
                    page.route("**/*",lambda r:r.continue_() if r.request.url.startswith((origin+"/","data:","blob:")) else r.abort())
                    page.add_init_script("localStorage.setItem('winkterm-language','en');localStorage.setItem('winkterm-theme','dark');")
                    page.goto(origin);password=page.locator('input[type=password]:visible');password.fill(key);password.press("Enter")
                    selector=page.locator("[data-cli-chat-source]:visible")
                    expect(selector).to_be_visible(timeout=20000)
                    assert any(c["httpOnly"] for c in ctx.cookies() if c["name"].startswith("winkterm_session_"))
                    selector.select_option("codex");expect(page.get_by_text("verify the installed Codex CLI",exact=False)).to_be_visible()
                    page.get_by_role("button",name="Open Local agents",exact=True).click()
                    expect(page.locator("[data-desktop-ai-workspace] [role=tab][aria-selected=true]")).to_have_text("Local agents")
                    path_picker=page.locator("[data-cli-path-select]:visible")
                    path_picker.select_option(str(cli))
                    page.get_by_role("button",name="Verify installed CLI",exact=True).click()
                    page.get_by_role("dialog").get_by_role("button",name="Verify",exact=True).click()
                    field=page.get_by_role("textbox",name="CLI message",exact=True)
                    expect(field).to_be_visible()
                    field.fill("fixture-question first");field.press("Enter")
                    expect(page.locator(".cli-chat-bubble p").last).to_have_text("fixture-answer")
                    field.fill("fixture-question second");field.press("Enter")
                    expect(page.locator(".cli-chat-bubble")).to_have_count(4)
                    inputs=[json.loads(s)["input"] for s in log.read_text().splitlines() if "input" in json.loads(s)]
                    assert len(inputs)==2 and all(x in inputs[-1] for x in ("fixture-question first","fixture-answer","fixture-question second"))
                    scenario.write_text("slow");field.fill("fixture-question slow");field.press("Enter")
                    page.get_by_role("button",name="Stop",exact=True).click()
                    expect(page.get_by_role("status").filter(has_text="Stopped.")).to_be_visible()
                    scenario.write_text("logged-out");field.fill("fixture-question logout");field.press("Enter")
                    expect(page.get_by_role("status").filter(has_text="Sign in to this CLI")).to_be_visible()
                    assert not any("fixture-question logout" in json.loads(s).get("input","") for s in log.read_text().splitlines())
                    browser.close()
                print("PASS real Rust sidecar+real Chromium production UI+offline Codex stdio: Rust session, app setup navigation, verify notification, tool-free two-turn context, Stop, logout; 0 real providers.")
            finally:
                proc.stdin.close()
                try:proc.wait(timeout=12)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()

if __name__=="__main__":run(Path(sys.argv[1]).resolve(strict=True),Path(sys.argv[2]).resolve(strict=True))
