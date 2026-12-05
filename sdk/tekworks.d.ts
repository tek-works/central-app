/*
 * Types of `window.tw`, for tool authors. The app adds the script itself.
 *
 * SPDX-License-Identifier: Apache-2.0
 */

export type Permission =
    | "net.dns"
    | "net.tcp"
    | "net.scan"
    | "net.http"
    | "net.private"
    | "notifications"
    | "monitors"
    | "files.save"
    | "engine"
    | "hosted.monitors";

export type ErrorCode =
    | "invalid_request"
    | "not_found"
    | "permission_denied"
    | "blocked_address"
    | "limit"
    | "tool_disabled"
    | "network"
    | "timeout"
    /** The engine is not running, or went away. */
    | "engine_unavailable"
    /** `hosted`: nobody is signed in. */
    | "signed_out"
    | "unavailable"
    | "forbidden"
    | "internal";

export interface TekWorksError extends Error {
    code: ErrorCode | (string & {});
}

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

export interface AppInfo {
    appVersion: string;
    toolId: string;
    toolVersion: string;
    platform: "linux" | "windows" | "macos" | "android" | "ios";
    permissions: Permission[];
    extensionPoints: { id: string; description: string }[];
    addons: { id: string; version: string; uses: string[] }[];
}

export interface StoredRecord {
    id: string;
    series: string;
    /** ISO-8601. */
    time: string;
    data: { [key: string]: Json };
}

export interface Selection {
    dataType: string;
    series?: string;
    /** ISO-8601, inclusive. */
    from?: string;
    to?: string;
}

export interface Monitor {
    /** 1 to 48 letters, digits, `-` or `_`. */
    id: string;
    name: string;
    kind: "tcp" | "dns" | "http";
    /** `host:port`, a host name, or an http(s) address, by kind. */
    target: string;
    /** 30 to 86400. */
    intervalSec: number;
    /** 1 to 10. */
    failuresBeforeAlert: number;
    enabled: boolean;
}

export interface MonitorState extends Monitor {
    /** `null` until the first verdict. */
    down: boolean | null;
}

/** What a connection attempt found. */
export type TcpReason = "open" | "refused" | "timeout" | "unreachable" | "error";

export interface ScanHit {
    port: number;
    reason: TcpReason;
    /** For `open` and `refused`. */
    latencyMs: number | null;
}

export interface ScanProgress {
    /** Ports tried so far, of `total`. */
    done: number;
    total: number;
    /** What is new since the last time. */
    results: ScanHit[];
}

export interface ScanResult {
    scanId: string;
    /** The address every port was tried on; `null` if the name did not resolve. */
    address: string | null;
    total: number;
    done: number;
    cancelled: boolean;
    /** Why nothing was tried. */
    error: string | null;
    durationMs: number;
    /** Every port tried, ascending. */
    results: ScanHit[];
}

export interface EngineStatus {
    state: "starting" | "running" | "stopped" | "unsupported" | "failed";
    /** What the running engine calls itself. */
    version: string | null;
    error: string | null;
    /** The member lets it run while the app is closed. */
    background: boolean;
    /** As the engine reports it; `null` while it is not running. */
    capture: { available: boolean; granted: boolean; detail: string } | null;
}

/** The engine's sequence step; the tool's own documentation defines it. */
export type Step = { [key: string]: Json };

export type SequenceRef =
    | { builtin: string; params?: Record<string, string> }
    | { custom: { transport: "tcp" | "udp" | "tls"; steps: Step[] } };

export interface HostedMonitorInput {
    /** A UUID the tool chooses; `put` with the same one replaces. */
    id: string;
    /** 1 to 60 characters. */
    name: string;
    enabled: boolean;
    target: { host: string; port: number | null; protocol: "tcp" | "udp" | "icmp" };
    sequence: SequenceRef;
    intervalSec: number;
    /** 100 to 30000. */
    timeoutMs: number;
}

export interface HostedMonitor extends HostedMonitorInput {
    state: "up" | "down" | "degraded" | "unknown";
    lastCheckedAt: string | null;
    lastLatencyMs: number | null;
}

export interface HostedPoint {
    time: string;
    /** Share of checks that succeeded, 0 to 1. */
    up: number;
    latencyMs: number | null;
    lossPct: number;
    worker: string | null;
}

export interface Events {
    theme: { theme: "dark" | "light"; scale: number };
    visibility: { visible: boolean };
    "monitor-result": {
        monitorId: string;
        name: string;
        kind: Monitor["kind"];
        target: string;
        ok: boolean;
        latencyMs: number | null;
        error: string | null;
        down: boolean | null;
        time: string;
    };
    /** Raw form; use `tw.engine.on`. */
    "engine-event": { event: string; data: Json };
    /** Raw form; use `onProgress` of `tcpScan`. */
    "scan-progress": {
        scanId: string;
        done: number;
        total: number;
        results: [port: number, reason: TcpReason, latencyMs: number | null][];
    };
}

export interface TekWorks {
    app: { info(): Promise<AppInfo> };
    storage: {
        put(record: {
            dataType: string;
            series?: string;
            time?: string;
            data: { [key: string]: Json };
        }): Promise<{ id: string }>;
        /** Newest first; `limit` is at most 500. */
        query(
            query: Selection & { limit?: number; cursor?: string },
        ): Promise<{ items: StoredRecord[]; nextCursor: string | null }>;
        delete(query: Selection): Promise<{ deleted: number }>;
        kv: {
            get(key: string): Promise<Json>;
            set(key: string, value: Json): Promise<null>;
            delete(key: string): Promise<null>;
        };
    };
    net: {
        resolve(request: {
            host: string;
            timeoutMs?: number;
        }): Promise<{ addresses: string[]; latencyMs: number; error: string | null }>;
        tcpConnect(request: {
            host: string;
            port: number;
            timeoutMs?: number;
        }): Promise<{
            open: boolean;
            reason: TcpReason;
            /** For `open` and `refused`. */
            latencyMs: number | null;
            /** The address connected to; `null` if none was tried. */
            address: string | null;
            /** A description, for people. */
            error: string | null;
        }>;
        /**
         * Many ports of one host, fast: up to 200 connections a second, one scan
         * at a time. Needs `net.tcp` and `net.scan`. Abort `signal` to stop; it
         * then resolves with `cancelled` and what was tried.
         */
        tcpScan(request: {
            host: string;
            /** 1 to 65535 of them, tried in this order, each once. */
            ports: number[];
            /** Per connection, 100 to 30000; 1000 if not given. */
            timeoutMs?: number;
            onProgress?: (progress: ScanProgress) => void;
            signal?: AbortSignal;
        }): Promise<ScanResult>;
        http(request: {
            url: string;
            method?: "GET" | "HEAD";
            headers?: Record<string, string>;
            timeoutMs?: number;
        }): Promise<{
            /** 0 when no response arrived; `error` says why. */
            status: number;
            headers: Record<string, string>;
            body: string;
            truncated: boolean;
            latencyMs: number;
            tls: { certificateSha256: string | null } | null;
            error: string | null;
        }>;
    };
    /** The tool's own `.wasm` files; paths are relative to the page. */
    wasm: {
        bytes(path: string): Promise<Uint8Array<ArrayBuffer>>;
        instantiate(
            path: string,
            imports?: WebAssembly.Imports,
        ): Promise<WebAssembly.WebAssemblyInstantiatedSource>;
    };
    alerts: {
        raise(alert: { severity: "info" | "warning" | "critical"; title: string; message?: string }): Promise<null>;
    };
    monitors: {
        set(monitor: Monitor): Promise<MonitorState[]>;
        list(): Promise<MonitorState[]>;
        remove(id: string): Promise<MonitorState[]>;
    };
    /** Needs the `engine` permission and an `engine` in `tool.json`. */
    engine: {
        status(): Promise<EngineStatus>;
        /**
         * One request to the engine: `params` at most 1 MiB, answered within
         * 60 s. Rejects with the engine's own error, `engine_unavailable` or
         * `timeout`. `hello`, `shutdown` and `sync.*` are the app's.
         */
        call<T = Json>(method: string, params?: unknown): Promise<T>;
        /** `alert` events are not among these: the app lists them itself. */
        on<T = Json>(event: string, listener: (data: T) => void): () => void;
        restart(): Promise<null>;
        /** Asks the app to show its capture setup prompt. Changes nothing by itself. */
        captureSetup(): Promise<{ requested: boolean }>;
    };
    /** Needs the `hosted.monitors` permission and a signed-in member. */
    hosted: {
        list(): Promise<{ monitors: HostedMonitor[]; limit: number; used: number; minIntervalSec: number }>;
        put(monitor: HostedMonitorInput | HostedMonitor): Promise<HostedMonitor>;
        delete(id: string): Promise<{ ok: true }>;
        results(
            id: string,
            range?: { from?: string; to?: string; maxPoints?: number },
        ): Promise<{ points: HostedPoint[] }>;
    };
    files: { save(file: { name: string; text: string } | { name: string; base64: string }): Promise<{ saved: boolean }> };
    sync: {
        status(): Promise<{ status: "unsupported" | "off" | "on" | "needsConsent"; enabled: string[] }>;
        /** Asks the app to show its consent prompt. Grants nothing by itself. */
        request(): Promise<{ requested: boolean }>;
    };
    on<E extends keyof Events>(event: E, listener: (data: Events[E]) => void): () => void;
    extensions: {
        on<T = unknown>(point: string, handler: (contribution: T) => void): void;
        add<T = unknown>(point: string, contribution: T): void;
    };
}

declare global {
    interface Window {
        readonly tw: TekWorks;
    }
    const tw: TekWorks;
}
