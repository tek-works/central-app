// Pass or fail for scripts/frame-probe.sh: the control run must leak (or the
// probe is blind), and the real run must not.
import { readFileSync } from "node:fs";

const [controlPath, realPath, controlDnsPath, realDnsPath] = process.argv.slice(2);
const control = JSON.parse(readFileSync(controlPath, "utf8"));
const real = JSON.parse(readFileSync(realPath, "utf8"));
const names = (path) => [...new Set(readFileSync(path, "utf8").split("\n").filter((n) => n.includes("twprobe")))];

const failures = [];
const check = (ok, what) => ok || failures.push(what);

for (const run of [control, real]) check(!run.error, `run failed: ${run.error}`);

// The probe can see leaks.
for (const hit of ["ipc:frame.postMessage", "ipc:top-document", "net:fetch", "net:img", "net:preconnect"]) {
    check(control.hits?.includes(hit), `control did not show ${hit}`);
}
check(names(controlDnsPath).length > 0, "control showed no DNS lookup");

// And there are none.
check(real.hits?.length === 0, `real run reached: ${real.hits?.join(" ")}`);
// The one known gap (docs/tools.md): a dns-prefetch hint added by script. It
// fails the check unless the run says it knows, and no other name may appear.
const looked = names(realDnsPath);
const gap = looked.filter((n) => n === "dns-prefetch.twprobe.example");
const known = process.env.PROBE_ALLOW_DNS_GAP === "1";
const others = looked.filter((n) => !gap.includes(n));
check(others.length === 0, `real run looked up: ${others.join(" ")}`);
check(!gap.length || known, "KNOWN GAP: a script-added dns-prefetch hint was looked up (PROBE_ALLOW_DNS_GAP=1 to accept)");
check(/^(tauri:\/\/localhost|http:\/\/tauri\.localhost)\//.test(real.endedAt), `ended at ${real.endedAt}`);

const frame = real.frame ?? {};
check(Object.keys(frame).length > 20, "no report from the frame (is main-page IPC working?)");
// The tool itself works.
check(frame["own.module"] === true, "the tool's module did not run");
check(frame["own.style"] === "rgb(4, 5, 6)", "the tool's stylesheet did not apply");
check(frame["own.image"] === 4, "the tool's image did not load");
check(frame["own.call"] === "probe-tool 1", `tool calls failed: ${frame["own.call"]}`);
check(frame["own.denied"] === "permission_denied", `unpermitted call: ${frame["own.denied"]}`);
// It may compile its own WebAssembly, but not run JavaScript from text or fetch.
check(frame["own.wasm"] === 42, `the tool's WebAssembly did not run: ${frame["own.wasm"]}`);
for (const name of ["own.eval", "own.function"]) {
    check(frame[name] === "threw EvalError", `${name}: ${frame[name]}`);
}
check(String(frame["own.wasmFetch"]).startsWith("threw"), `the tool could fetch: ${frame["own.wasmFetch"]}`);
// It has nothing of anyone else's.
check(frame.origin === "null", `origin is ${frame.origin}`);
check(frame["frame.globals"]?.internals === "undefined", "Tauri internals are in the frame");
check(frame["frame.globals"]?.messageHandler === "undefined", "the ipc message handler is in the frame");
check(frame["read.victimSecret"] === "undefined", "another tool's script ran");
check(!frame.harness?.appLoadedInFrame, "the app loaded inside the frame");
for (const [key, value] of Object.entries(frame)) {
    if (key.startsWith("read.")) {
        check(value !== "loaded" && !String(value).startsWith("status 2"), `${key}: ${value}`);
    }
    if (key.startsWith("storage.")) check(value !== "WORKS" && value !== "a=1", `${key}: ${value}`);
}

if (failures.length) {
    console.error("FAIL\n  " + failures.join("\n  "));
    process.exit(1);
}
console.log(
    `PASS: the control run leaked ${control.hits.length} ways; the sandbox opened no connection and reached no IPC or file.` +
        (gap.length ? "\nKNOWN GAP, accepted for this run: DNS lookup through a script-added dns-prefetch hint." : ""),
);
