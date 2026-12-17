"""Exercise the packaged Pages site with the runner's Chrome and ChromeDriver."""

import json
import subprocess
import time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.error import HTTPError
from urllib.request import Request, urlopen

SITE = Path("studio/.nsh/out/web/Kiseki Studio")
DRIVER = "http://127.0.0.1:9515"


def request(path: str, method: str, data: dict[str, object] | None = None) -> object:
    body = json.dumps(data).encode() if data is not None else None
    req = Request(DRIVER + path, body, {"Content-Type": "application/json"}, method=method)
    try:
        with urlopen(req, timeout=45) as response:
            return json.load(response)["value"]
    except HTTPError as error:
        raise RuntimeError(error.read().decode()) from error


def verify(session: str, url: str) -> None:
    def evaluate(script: str) -> object:
        return request(session + "/execute/sync", "POST", {"script": script, "args": []})

    def wait_for(condition: str) -> None:
        for _ in range(100):
            if evaluate("return " + condition):
                return
            time.sleep(0.2)
        body = evaluate("return document.body.innerText.slice(0, 800)")
        raise RuntimeError(f"Timed out waiting for {condition}: {body}")

    request(session + "/url", "POST", {"url": url})
    wait_for("document.querySelector('textarea') && document.body.innerText.includes('spell_demo.dmk')")
    for path in Path("assets").glob("*/*"):
        if path.suffix in {".dmk", ".world", ".wgsl"}:
            wait_for(f"document.body.textContent.includes({json.dumps(path.name)})")

    # Use the real new-file button and a fresh navigation to check persistence.
    selector = """document.querySelector('[aria-label="新建 .dmk 符卡"], [aria-label="New .dmk Spell"]')"""
    wait_for(selector)
    button = evaluate("return " + selector)
    if not isinstance(button, dict):
        raise RuntimeError("Missing new spell button")
    element = button["element-6066-11e4-a52e-4f735466cecf"]
    request(f"{session}/element/{element}/click", "POST", {})
    wait_for("document.body.textContent.includes('spell_custom_01.dmk')")
    request(session + "/refresh", "POST", {})
    wait_for("document.body.textContent.includes('spell_custom_01.dmk')")


def main() -> None:
    if not (SITE / "index.html").is_file():
        raise FileNotFoundError(SITE / "index.html")
    handler = partial(SimpleHTTPRequestHandler, directory=SITE.parent)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        driver = subprocess.Popen(["chromedriver", "--port=9515"])
        try:
            for _ in range(50):
                try:
                    status = request("/status", "GET")
                    if isinstance(status, dict) and status.get("ready"):
                        break
                except OSError:
                    if driver.poll() is not None:
                        raise RuntimeError("ChromeDriver exited during startup")
                time.sleep(0.1)
            chrome = {"args": ["--headless", "--window-size=1440,900"]}
            capabilities = {"alwaysMatch": {"browserName": "chrome", "goog:chromeOptions": chrome}}
            result = request("/session", "POST", {"capabilities": capabilities})
            if not isinstance(result, dict):
                raise RuntimeError("ChromeDriver did not create a session")
            session = "/session/" + result["sessionId"]
            try:
                verify(session, f"http://127.0.0.1:{server.server_port}/Kiseki%20Studio/")
            finally:
                request(session, "DELETE")
        finally:
            driver.terminate()
            driver.wait(timeout=10)
            server.shutdown()


if __name__ == "__main__":
    main()
