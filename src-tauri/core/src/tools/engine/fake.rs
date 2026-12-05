//! A stand-in engine for tests: a small Python script speaking protocol 1.

use std::path::Path;

/// `serve` as an engine does it. `ENGINE_MODE` in the script's first lines is
/// replaced to make it misbehave.
const SCRIPT: &str = r##"#!/usr/bin/env python3
import json, os, socket, sys, threading, time
MODE = "ENGINE_MODE"
args = sys.argv[1:]
assert args[0] == "serve"
opt = lambda n: args[args.index(n) + 1]
data, endpoint, token = opt("--data-dir"), opt("--endpoint"), open(opt("--token-file")).read().strip()
open(os.path.join(data, "starts"), "a").write(" ".join(a for a in args if a == "--exit-with-stdin") + "\n")
if MODE == "crash":
    sys.stderr.write("cannot open the database\n")
    sys.exit(3)
if MODE == "deaf":
    open(os.path.join(data, "pid"), "a").write(str(os.getpid()) + "\n")
    time.sleep(600)
    sys.exit(0)
if os.path.exists(endpoint):
    try:
        probe = socket.socket(socket.AF_UNIX); probe.connect(endpoint); sys.exit(0)
    except OSError:
        os.unlink(endpoint)
server = socket.socket(socket.AF_UNIX)
server.bind(endpoint)
os.chmod(endpoint, 0o600)
server.listen()
def leave():
    try: os.unlink(endpoint)
    except OSError: pass
    os._exit(0)
if "--exit-with-stdin" in args:
    def stdin():
        sys.stdin.read()
        leave()
    threading.Thread(target=stdin, daemon=True).start()
def log(name, value):
    open(os.path.join(data, name), "a").write(json.dumps(value) + "\n")
def serve(conn):
    f = conn.makefile("rwb")
    def send(m):
        f.write((json.dumps(m) + "\n").encode()); f.flush()
    greeted = False
    for line in f:
        r = json.loads(line)
        m, p, i = r["method"], r.get("params"), r["id"]
        ok = lambda result: send({"id": i, "ok": True, "result": result})
        if not greeted:
            if m != "hello" or p.get("token") != token:
                break
            greeted = True
            ok({"version": "9.9.9", "protocol": 1, "pid": os.getpid()})
        elif m == "status":
            ok({"version": "9.9.9", "capture": {"available": True, "granted": False, "detail": "no rights"}})
        elif m == "shutdown":
            log("shutdowns", 1); ok({})
            if MODE != "stubborn":
                conn.shutdown(socket.SHUT_RDWR); leave()
        elif m == "echo":
            ok(p)
        elif m == "emit":
            send({"event": p["event"], "data": p["data"]}); ok({})
        elif m == "die":
            os._exit(1)
        elif m == "sync.config":
            log("config", p); ok({})
        elif m == "sync.take":
            path = os.path.join(data, "queue-" + p["dataType"])
            queue = json.load(open(path)) if os.path.exists(path) else []
            batch = queue[:p["limit"]]
            ok({"records": batch, "cursor": str(len(batch)) if batch else None})
        elif m == "sync.ack":
            path = os.path.join(data, "queue-" + p["dataType"])
            queue = json.load(open(path))
            json.dump(queue[int(p["cursor"]):], open(path, "w"))
            log("acks", p); ok({})
        else:
            send({"id": i, "ok": False, "error": {"code": "invalid", "message": "unknown method"}})
    conn.close()
while True:
    conn, _ = server.accept()
    threading.Thread(target=serve, args=(conn,), daemon=True).start()
"##;

pub fn bytes(mode: &str) -> Vec<u8> {
    SCRIPT.replacen("ENGINE_MODE", mode, 1).into_bytes()
}

/// Write it as a program at `path`.
pub fn install(path: &Path, mode: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes(mode)).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Tests that need it are skipped without Python.
pub fn python() -> bool {
    std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}
