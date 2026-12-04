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
            http: (request) => call("net.http", request),
        },
        alerts: { raise: (alert) => call("alerts.raise", alert) },
        monitors: {
            set: (monitor) => call("monitors.set", monitor),
            list: () => call("monitors.list"),
            remove: (id) => call("monitors.remove", { id }),
        },
        files: { save: (file) => call("files.save", file) },
        sync: {
            status: () => call("sync.status"),
            request: () => call("sync.request"),
        },
        /** `theme`, `visibility`, `monitor-result`. Returns a function that stops listening. */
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
