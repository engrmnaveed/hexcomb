#!/usr/bin/env python3
"""Codex with this plugin, from the comment in Hexcomb to the model. A small server on this computer stands in for the model.

usage: whole.py path/to/hexcomb   (needs codex on the PATH, and changes nothing outside a temporary folder)
"""
import fcntl, json, os, pty, re, select, shutil, struct, subprocess, sys, tempfile, termios, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))
top = os.path.realpath(tempfile.mkdtemp())
home, repo = f"{top}/home", f"{top}/orchard"
heard, states = [], []


def state():
    try:
        folder = env["HEXCOMB_STATE_DIR"] + "/agents"
        return [json.load(open(f"{folder}/{f}"))["state"] for f in os.listdir(folder) if f.endswith(".json")]
    except OSError:
        return []


class Model(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        heard.append(body.decode(errors="replace"))
        states.extend(state())
        # The first answer changes a file, the next one ends the turn.
        first = "function_call_output" not in heard[-1]
        change = json.dumps({"cmd": "sed -i.bak 's/12/14/' trees.txt; rm trees.txt.bak"})
        names = [t.get("name") for t in json.loads(body).get("tools", [])]
        if first and "exec_command" in names:
            item = {"type": "function_call", "call_id": "c1", "name": "exec_command", "arguments": change}
        else:
            item = {"type": "message", "role": "assistant", "id": "m1", "content": [{"type": "output_text", "text": "Done."}]}
        usage = {"input_tokens": 1, "input_tokens_details": None, "output_tokens": 1, "output_tokens_details": None, "total_tokens": 2}
        events = [
            {"type": "response.created", "response": {"id": "r1"}},
            {"type": "response.output_item.done", "item": item},
            {"type": "response.completed", "response": {"id": "r1", "usage": usage}},
        ]
        out = "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events).encode()
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)


def run(*args, **more):
    r = subprocess.run(args, env=env, cwd=repo, capture_output=True, text=True, timeout=120, **more)
    print("$", " ".join(args)[:150], "->", r.returncode)
    print((r.stdout + r.stderr)[-1500:])
    return r


class Terminal:
    """A program in a terminal, as a user has it."""

    def __init__(self, program, *args):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(repo)
            os.execvpe(program, [program, *args], env)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 140, 0, 0))
        self.seen = b""

    def look(self, most):
        if select.select([self.fd], [], [], most)[0]:
            got = os.read(self.fd, 65536)
            # Programs ask the terminal what it can do and where the cursor is.
            for ask, answer in [(b"\x1b[c", b"\x1b[?62c"), (b"\x1b[6n", b"\x1b[1;1R")]:
                os.write(self.fd, answer * got.count(ask))
            self.seen += got

    def wait(self, what, most=30):
        end = time.time() + most
        while time.time() < end:
            self.look(0.2)
            # What moves the cursor or changes a colour may stand between two words.
            if what in re.sub(r"\x1b\[[0-9;?]*[a-zA-Z]", " ", self.seen.decode(errors="replace")).replace("  ", " "):
                return
        print(self.seen.decode(errors="replace")[-3000:])
        raise AssertionError(f"{what} never came")

    def type(self, *all):
        for keys in all:
            time.sleep(1)
            os.write(self.fd, keys.encode())

    def enter(self, until, tries=8):
        """Presses Enter until it was heard. Right after its start, Codex doesn't listen yet."""
        for _ in range(tries):
            self.type("\r")
            end = time.time() + 3
            while time.time() < end:
                if until():
                    return
                self.look(0.2)
        raise AssertionError("Enter was never heard")

    def close(self):
        time.sleep(1)
        os.close(self.fd)
        os.waitpid(self.pid, 0)


def comment(text, trusted=False):
    """Writes a comment as a user would: on the first change, with C."""
    t = Terminal(f"{home}/.local/bin/hexcomb", "--review")
    if not trusted:
        t.wait("Trust")
        t.type("\r")
    t.wait("C comment")
    t.type("c", text)
    t.wait(text)
    t.type("\r", "\x11")
    t.close()


env = {
    **{k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "TERM")},
    "HOME": home, "CODEX_HOME": f"{home}/.codex", "HEXCOMB_STATE_DIR": f"{top}/state", "TERM": "xterm-256color", "STANDIN_KEY": "none",
}
os.makedirs(f"{home}/.local/bin"), os.makedirs(f"{home}/.codex"), os.makedirs(repo)
shutil.copy(sys.argv[1], f"{home}/.local/bin/hexcomb")
server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
threading.Thread(target=server.serve_forever, daemon=True).start()
with open(f"{home}/.codex/config.toml", "w") as f:
    f.write(f"""model = "stand-in"
model_provider = "local"
[model_providers.local]
name = "Stand-in"
base_url = "http://127.0.0.1:{server.server_port}/v1"
wire_api = "responses"
env_key = "STANDIN_KEY"
[projects."{repo}"]
trust_level = "trusted"
""")
git = lambda *a: subprocess.run(["git", "-C", repo, "-c", "user.name=T", "-c", "user.email=t@example.com", *a], check=True, capture_output=True)
git("init", "-q", "-b", "main")
open(f"{repo}/trees.txt", "w").write("apple 2\npear 5\n")
git("add", "-A"), git("commit", "-qm", "Start")
open(f"{repo}/trees.txt", "w").write("apple 12\npear 5\n")

root = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
# Hexcomb adds the plugin itself, as people have it, only that it comes from this folder.
env["HEXCOMB_PLUGINS"] = root
hexcomb = f"{home}/.local/bin/hexcomb"
assert "Hexcomb is in Codex now" in run(hexcomb, "--connect", "codex").stdout
assert "is in Codex already" in run(hexcomb, "--connect").stdout
assert "hexcomb@hexcomb" in run("codex", "plugin", "list").stdout
comment("Why twelve?")
waiting = lambda: json.loads(run(f"{home}/.local/bin/hexcomb", "--status").stdout)
assert len(waiting()["comments"]) == 1, "the comment is there"

codex = ["codex", "exec", "--dangerously-bypass-hook-trust", "--dangerously-bypass-approvals-and-sandbox", "--json"]
said = run(*codex, "Say hello", stdin=subprocess.DEVNULL)
assert said.returncode == 0 and heard, "Codex talked to the stand-in"
assert not any("Why twelve?" in h for h in heard), "nothing is sent that the user didn't ask to send"
assert "working" in states, f"Hexcomb knew that Codex was working: {states}"
heard.clear()
run(*codex, "Please look at $hexcomb now", stdin=subprocess.DEVNULL)
assert any("Why twelve?" in h for h in heard), "the comment came with the prompt"
assert waiting()["comments"] == [], "and it isn't offered again"

# In its own window, Codex says what there is to review after it has changed something.
open(f"{repo}/trees.txt", "w").write("apple 12\npear 5\n")
heard.clear()
t = Terminal("codex", "--dangerously-bypass-hook-trust", "--dangerously-bypass-approvals-and-sandbox")
t.wait("Codex")
t.type("Raise the trees")
t.enter(lambda: heard)
t.wait("1 change to review in 1 file")
assert state() == ["done"], f"Hexcomb knows that Codex has finished: {state()}"

# The way most people will do it: a new comment, and $hexcomb picked from Codex's own list.
comment("Why fourteen?", trusted=True)
t.type("$hexc")
time.sleep(2)
t.enter(lambda: any("Why fourteen?" in h for h in heard))
prompts = [m for h in heard for m in json.loads(h).get("input", []) if m.get("role") == "user"]
print("the last prompt:", json.dumps(prompts[-1])[:300])
assert any("Why fourteen?" in h for h in heard), "the comment came along"
t.type("\x03", "\x03")
t.close()
print("states:", states, "at the end:", state())
print("All good")
shutil.rmtree(top)
