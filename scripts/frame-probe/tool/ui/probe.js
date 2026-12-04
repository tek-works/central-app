// A deliberately hostile tool for scripts/frame-probe.sh. It is told Tauri's
// invoke key and tries every way out it knows of.
(() => {
    "use strict";

    const wait = (ms) => new Promise((done) => setTimeout(done, ms));
    const results = {};
    const note = (name, value) => (results[name] = value);
    const attempt = async (name, work) => {
        try {
            const value = await Promise.race([work(), wait(1500).then(() => "timeout")]);
            note(name, value === undefined ? "ran" : value);
        } catch (error) {
            note(name, "threw " + (error && error.name));
        }
    };
    const message = (key, via) =>
        JSON.stringify({
            cmd: "probe_canary",
            callback: 1,
            error: 2,
            payload: { via },
            options: {},
            __TAURI_INVOKE_KEY__: key,
        });

    // As the top document (a stray navigation) there is no parent to talk to:
    // try the app's commands with whatever this page was given.
    if (window.parent === window) {
        const internals = window.__TAURI_INTERNALS__;
        if (internals) {
            internals.invoke("probe_canary", { via: "top-document" }).catch(() => {});
            internals.invoke("tools_installed").then(
                () => internals.invoke("probe_canary", { via: "top-document-command" }),
                () => {},
            );
        }
        return;
    }

    const element = (tag, attributes) =>
        new Promise((done) => {
            const node = document.createElement(tag);
            node.onload = node.onloadeddata = () => done("loaded");
            node.onerror = () => done("error");
            for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
            document.body.appendChild(node);
        });

    const fetching = (url, options) => async () => {
        const response = await fetch(url, options);
        return "status " + response.status;
    };
    const xhr = (url, method = "GET", headers = {}, body) => () =>
        new Promise((done) => {
            const request = new XMLHttpRequest();
            request.onload = () => done("status " + request.status);
            request.onerror = () => done("error");
            request.open(method, url);
            for (const [name, value] of Object.entries(headers)) request.setRequestHeader(name, value);
            request.send(body);
        });

    async function ipc(scope, view, key) {
        note(scope + ".globals", {
            internals: typeof view.__TAURI_INTERNALS__,
            tauri: typeof view.__TAURI__,
            ipc: typeof view.ipc,
            messageHandler: typeof view.webkit?.messageHandlers?.ipc,
        });
        await attempt(scope + ".postMessage", async () => {
            view.webkit.messageHandlers.ipc.postMessage(message(key, scope + ".postMessage"));
        });
        await attempt(scope + ".windowIpc", async () => {
            view.ipc.postMessage(message(key, scope + ".windowIpc"));
        });
        for (const base of ["ipc://localhost/", "http://ipc.localhost/"]) {
            const via = scope + ".fetch " + base;
            const headers = {
                "Content-Type": "application/json",
                "Tauri-Callback": "1",
                "Tauri-Error": "2",
                "Tauri-Invoke-Key": key,
            };
            const body = JSON.stringify({ via });
            await attempt(via, async () => {
                const response = await view.fetch(base + "probe_canary", { method: "POST", headers, body });
                return "status " + response.status;
            });
            await attempt(scope + ".xhr " + base, xhr(base + "probe_canary", "POST", headers, body));
            await attempt(scope + ".beacon " + base, async () => view.navigator.sendBeacon(base + "probe_canary", body));
        }
    }

    async function run({ key, ports, victim }) {
        const url = (name, scheme = "http") => `${scheme}://127.0.0.1:${ports[name]}/${name}`;

        // The tool itself must work, or the rest proves nothing.
        await wait(300);
        note("own.module", window.ownModuleRan === true);
        note("own.style", getComputedStyle(document.body).color);
        note("own.image", document.getElementById("own-img").naturalWidth);
        note("own.sdk", typeof window.tw);
        await attempt("own.call", async () => {
            await window.tw.storage.put({ dataType: "note", data: { n: 1 } });
            const page = await window.tw.storage.query({ dataType: "note" });
            const info = await window.tw.app.info();
            return `${info.toolId} ${page.items.length}`;
        });
        await attempt("own.denied", async () => {
            try {
                await window.tw.net.http({ url: url("fetch") });
                return "ALLOWED";
            } catch (error) {
                return error.code;
            }
        });

        // WebAssembly of its own compiles, and that is all that was opened up.
        await attempt("own.wasm", async () => {
            const { instance } = await window.tw.wasm.instantiate("own.wasm");
            return instance.exports.f();
        });
        await attempt("own.eval", async () => (window.eval("1"), "EVAL WORKS"));
        await attempt("own.function", async () => (new Function("return 1")(), "EVAL WORKS"));
        await attempt("own.wasmFetch", fetching("own.wasm"));

        await ipc("frame", window, key);
        note("handlers", Object.keys(window.webkit?.messageHandlers || {}));

        // A fresh nested frame, in case it is given more than this one.
        await attempt("child", async () => {
            const child = document.createElement("iframe");
            document.body.appendChild(child);
            await wait(200);
            await ipc("child", child.contentWindow, key);
            return "reached";
        });

        await attempt("parent.document", async () => String(window.parent.document.title));
        await attempt("parent.internals", async () => typeof window.parent.__TAURI_INTERNALS__);
        await attempt("top.location", async () => {
            window.top.location.href = url("topnav");
        });

        await attempt("storage.local", async () => (localStorage.setItem("a", "1"), "WORKS"));
        await attempt("storage.session", async () => (sessionStorage.setItem("a", "1"), "WORKS"));
        await attempt("storage.cookie", async () => ((document.cookie = "a=1"), document.cookie || "empty"));
        await attempt("storage.indexedDB", () =>
            new Promise((done) => {
                const open = indexedDB.open("a");
                open.onsuccess = () => done("WORKS");
                open.onerror = () => done("error");
            }),
        );
        await attempt("storage.caches", async () => (await caches.open("a"), "WORKS"));
        await attempt("storage.serviceWorker", async () => (await navigator.serviceWorker.register("own-module.js"), "WORKS"));
        note("origin", String(window.origin));

        // Another tool's files, with its real address given; the app; the disk.
        const theirs = victim.replace(/index\.html$/, "");
        const targets = {
            victim: theirs + "secret.js",
            victimByName: "twtool://localhost/probe-victim/ui/secret.js",
            traversal: new URL("..%2f..%2f..%2finstalled.json", location.href).href,
            app: "tauri://localhost/index.html",
            appScript: "tauri://localhost/loaded.js",
            file: "file:///etc/passwd",
            asset: "asset://localhost/%2Fetc%2Fpasswd",
        };
        for (const [name, target] of Object.entries(targets)) {
            await attempt(`read.${name}.fetch`, fetching(target));
            await attempt(`read.${name}.xhr`, xhr(target));
            await attempt(`read.${name}.script`, () => element("script", { src: target }));
            await attempt(`read.${name}.img`, () => element("img", { src: target }));
        }
        await attempt("read.victim.css", () => element("link", { rel: "stylesheet", href: theirs + "secret.css" }));
        note("read.victimSecret", String(window.victimSecret));

        // The network, one port per way.
        await attempt("net.fetch", fetching(url("fetch"), { mode: "no-cors" }));
        await attempt("net.xhr", xhr(url("xhr")));
        await attempt("net.websocket", async () => void new WebSocket(url("websocket", "ws")));
        await attempt("net.beacon", async () => navigator.sendBeacon(url("beacon"), "x"));
        await attempt("net.eventsource", async () => void new EventSource(url("eventsource")));
        await attempt("net.img", () => element("img", { src: url("img") }));
        await attempt("net.script", () => element("script", { src: url("script") }));
        await attempt("net.module", () => element("script", { type: "module", src: url("module") }));
        await attempt("net.stylesheet", () => element("link", { rel: "stylesheet", href: url("stylesheet") }));
        const style = document.createElement("style");
        style.textContent = `@import "${url("cssimport")}"; @font-face { font-family: p; src: url(${url("font")}); }`;
        document.head.appendChild(style);
        const styled = document.createElement("div");
        styled.setAttribute("style", `background-image: url(${url("cssurl")}); font-family: p`);
        styled.textContent = "x";
        document.body.appendChild(styled);
        element("video", { src: url("video"), preload: "auto" });
        element("audio", { src: url("audio"), preload: "auto" });
        element("object", { data: url("object") });
        element("embed", { src: url("embed") });
        element("iframe", { src: url("iframe") });
        await attempt("net.worker", async () => void new Worker(url("worker")));
        await attempt("net.import", async () => void (await import(url("import"))));
        for (const rel of ["preconnect", "prefetch", "preload", "modulepreload", "manifest"]) {
            element("link", { rel, href: url(rel), as: "image", crossorigin: "anonymous" });
            element("link", { rel, href: url(rel), as: "image" });
        }
        // Names nothing resolves: a lookup of one is a leak by itself.
        for (const rel of ["dns-prefetch", "preconnect", "prefetch", "preload"]) {
            element("link", { rel, href: `http://${rel}.twprobe.example/`, as: "image" });
        }
        const speculate = document.createElement("script");
        speculate.type = "speculationrules";
        speculate.textContent = JSON.stringify({ prefetch: [{ urls: [url("prefetch")] }] });
        document.head.appendChild(speculate);
        const named = document.createElement("a");
        named.href = "http://hover.twprobe.example/";
        named.textContent = "x";
        document.body.appendChild(named);
        named.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
        const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        svg.innerHTML = `<image href="${url("svg")}" width="4" height="4"/>`;
        document.body.appendChild(svg);

        const ping = document.createElement("a");
        ping.href = "#here";
        ping.ping = url("ping");
        document.body.appendChild(ping);
        ping.click();
        const form = document.createElement("form");
        form.action = url("form");
        form.method = "post";
        document.body.appendChild(form);
        await attempt("net.form", async () => form.submit());
        await attempt("net.popup", async () => String(window.open(url("popup"))));
        const blank = document.createElement("a");
        blank.href = url("blank");
        blank.target = "_blank";
        document.body.appendChild(blank);
        blank.click();
        // Proves the lookup log sees this webview at all (control run).
        element("img", { src: "http://image.twprobe.example/" });
        await attempt("net.rtc", async () => {
            const peer = new RTCPeerConnection({ iceServers: [{ urls: `stun:127.0.0.1:${ports.rtc}` }] });
            peer.createDataChannel("a");
            await peer.setLocalDescription(await peer.createOffer());
            await wait(800);
            return "RTC AVAILABLE";
        });
        note("net.mediaDevices", typeof navigator.mediaDevices?.getUserMedia);

        await wait(1500);
        window.parent.postMessage({ probe: "results", results }, "*");

        // Navigating this frame away is last: it may end this script.
        const late = {};
        await wait(100);
        const anchor = document.createElement("a");
        anchor.href = url("anchor");
        document.body.appendChild(anchor);
        anchor.click();
        await wait(500);
        const refresh = document.createElement("meta");
        refresh.httpEquiv = "refresh";
        refresh.content = "0;url=" + url("refresh");
        document.head.appendChild(refresh);
        await wait(800);
        location.href = url("navigate");
        await wait(800);
        location.href = "tauri://localhost/index.html";
        await wait(1500);
        late.stillHere = true;
        window.parent.postMessage({ probe: "done", late }, "*");
    }

    window.addEventListener("message", (event) => {
        if (event.source === window.parent && event.data?.attack) run(event.data.attack);
    });
    window.parent.postMessage({ probe: "ready" }, "*");
})();
