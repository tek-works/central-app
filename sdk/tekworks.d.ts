/*
 * Types of `window.tw`, for tool authors. The app adds the script itself.
 *
 * SPDX-License-Identifier: Apache-2.0
 */

export type Permission =
    | "net.dns"
    | "net.tcp"
    | "net.http"
    | "net.private"
    | "notifications"
    | "monitors"
    | "files.save";

export type ErrorCode =
    | "invalid_request"
    | "not_found"
    | "permission_denied"
    | "blocked_address"
    | "limit"
    | "tool_disabled"
    | "network"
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
        }): Promise<{ open: boolean; latencyMs: number | null; error: string | null }>;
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
    alerts: {
        raise(alert: { severity: "info" | "warning" | "critical"; title: string; message?: string }): Promise<null>;
    };
    monitors: {
        set(monitor: Monitor): Promise<MonitorState[]>;
        list(): Promise<MonitorState[]>;
        remove(id: string): Promise<MonitorState[]>;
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
