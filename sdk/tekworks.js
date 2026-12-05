/*
 * TekWorks tool SDK. See docs/tools.md.
 *
 * TekWorks adds this to a tool's page by itself, before the tool's own scripts:
 * there is nothing to include or bundle. It defines `window.tw`.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
(() => {
    "use strict";

    if (window.tw) return;

    const config = window.__tekworks || { extensionPoints: [] };
    // `<origin>/<session>/`: this script is served from `~sdk/` under it.
    const root = new URL("../", document.currentScript.src).href;
    const pending = new Map();
    const listeners = new Map();
    let next = 0;

    /** A failed call: `code` is stable, `message` is for people. */
    class TekWorksError extends Error {
        constructor(code, message) {
            super(message);
            this.name = "TekWorksError";
            this.code = code;
        }
    }

    function call(method, params) {
        return new Promise((resolve, reject) => {
            const id = "sdk" + ++next;
            pending.set(id, { resolve, reject });
            window.parent.postMessage({ tw: 1, id, method, params: params ?? null }, "*");
        });
    }

    function dispatch(event, data) {
        for (const listener of listeners.get(event) || []) {
            try {
                listener(data);
            } catch (error) {
                console.error(error);
            }
        }
    }

    window.addEventListener("message", (message) => {
        // Only the app, which is the parent, may answer or announce.
        const data = message.data;
        if (message.source !== window.parent || !data || data.tw !== 1) return;

        if (typeof data.event === "string") {
            dispatch(data.event, data.data);
            return;
        }
        const waiting = pending.get(data.id);
        if (!waiting) return;
        pending.delete(data.id);
        if (data.ok) waiting.resolve(data.result);
        else waiting.reject(new TekWorksError(data.error?.code ?? "internal", data.error?.message ?? "Failed."));
    });

    const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

    // A scan's results travel as [port, reason, latencyMs].
    const unpack = (results) => results.map(([port, reason, latencyMs]) => ({ port, reason, latencyMs }));

    async function tcpScan({ onProgress, signal, ...request }) {
        const scanId = "scan-" + Date.now().toString(36) + "-" + ++next;
        if (signal?.aborted) {
            const total = new Set(request.ports).size;
            return { scanId, address: null, total, done: 0, cancelled: true, error: null, durationMs: 0, results: [] };
        }
        let finished = false;
        const stopListening = onProgress
            ? tw.on("scan-progress", (data) => {
                  if (finished || data.scanId !== scanId) return;
                  deliver(onProgress, { done: data.done, total: data.total, results: unpack(data.results) });
              })
            : null;
        // Asked again if the app has not started the scan yet.
        const cancel = async () => {
            while (!finished) {
                const { cancelled } = await call("net.tcpScanCancel", { scanId }).catch(() => ({ cancelled: false }));
                if (cancelled) return;
                await sleep(50);
            }
        };
        try {
            const running = call("net.tcpScan", { ...request, scanId });
            signal?.addEventListener("abort", cancel, { once: true });
            const reply = await running;
            return { ...reply, results: unpack(reply.results) };
        } finally {
            finished = true;
            signal?.removeEventListener("abort", cancel);
            stopListening?.();
        }
    }

    async function wasmBytes(path) {
        const url = new URL(path, document.baseURI).href;
        if (!url.startsWith(root) || !url.endsWith(".wasm")) {
            throw new TekWorksError("invalid_request", "Give the path of a .wasm file of this tool.");
        }
        // The page may not fetch, so the app wraps the file in a script module.
        let module;
        try {
            module = await import(root + "~wasm/" + url.slice(root.length));
        } catch {
            throw new TekWorksError("not_found", `${path} could not be loaded.`);
        }
        // A module is loaded once: hand out copies.
        return module.default.slice();
    }

    // Extension points: the tool listens, add-ons add. Either may come first.
    const contributions = new Map();
    const handlers = new Map();

    function point(id) {
        if (!config.extensionPoints.includes(id)) {
            throw new TekWorksError("invalid_request", `This tool has no extension point "${id}".`);
        }
        if (!contributions.has(id)) contributions.set(id, []);
        if (!handlers.has(id)) handlers.set(id, []);
        return id;
    }

    function deliver(handler, value) {
        try {
            handler(value);
        } catch (error) {
            console.error(error);
        }
    }

    const tw = {
        Error: TekWorksError,
        app: { info: () => call("app.info") },
        storage: {
            put: (record) => call("storage.put", record),
            query: (query) => call("storage.query", query),
            delete: (query) => call("storage.delete", query),
            kv: {
                get: async (key) => (await call("storage.kv.get", { key })).value,
                set: (key, value) => call("storage.kv.set", { key, value }),
                delete: (key) => call("storage.kv.delete", { key }),
            },
        },
        net: {
            resolve: (request) => call("net.resolve", request),
            tcpConnect: (request) => call("net.tcpConnect", request),
            tcpScan,
            http: (request) => call("net.http", request),
        },
        wasm: {
            bytes: wasmBytes,
            instantiate: async (path, imports) => WebAssembly.instantiate(await wasmBytes(path), imports),
        },
        alerts: { raise: (alert) => call("alerts.raise", alert) },
        monitors: {
            set: (monitor) => call("monitors.set", monitor),
            list: () => call("monitors.list"),
            remove: (id) => call("monitors.remove", { id }),
        },
        files: { save: (file) => call("files.save", file) },
        /** The tool's own native program. Needs the `engine` permission. */
        engine: {
            status: () => call("engine.status"),
            call: (method, params) => call("engine.call", { method, params }),
            /** One of the engine's events. Returns a function that stops listening. */
            on: (event, listener) =>
                tw.on("engine-event", (message) => {
                    if (message?.event === event) listener(message.data);
                }),
            restart: () => call("engine.restart"),
            captureSetup: () => call("engine.captureSetup"),
        },
        /** Monitors TekWorks' servers run. Needs the `hosted.monitors` permission. */
        hosted: {
            list: () => call("hosted.list"),
            put: (monitor) => call("hosted.put", { monitor }),
            delete: (id) => call("hosted.delete", { id }),
            results: (id, range) => call("hosted.results", { ...range, id }),
        },
        sync: {
            status: () => call("sync.status"),
            request: () => call("sync.request"),
        },
        /** `theme`, `visibility`, `monitor-result`, `scan-progress`, `engine-event`. Returns a function that stops listening. */
        on(event, listener) {
            if (!listeners.has(event)) listeners.set(event, new Set());
            listeners.get(event).add(listener);
            return () => listeners.get(event).delete(listener);
        },
        extensions: {
            /** In the tool: be given everything add-ons contribute to a point. */
            on(id, handler) {
                handlers.get(point(id)).push(handler);
                for (const value of contributions.get(id)) deliver(handler, value);
            },
            /** In an add-on: contribute to a point of the tool. */
            add(id, value) {
                contributions.get(point(id)).push(value);
                for (const handler of handlers.get(id)) deliver(handler, value);
            },
        },
    };

    // Follow the app's theme and scale without the tool doing anything.
    tw.on("theme", ({ theme, scale } = {}) => {
        const root = document.documentElement;
        if (theme === "dark" || theme === "light") {
            root.dataset.theme = theme;
            root.style.colorScheme = theme;
        }
        if (typeof scale === "number" && scale > 0) root.style.fontSize = `${scale * 100}%`;
    });

    Object.defineProperty(window, "tw", { value: Object.freeze(tw) });
})();
