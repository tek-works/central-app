/**
 * A stand-in for the Rust shell so the UI runs in a plain browser. Loaded only
 * when `import.meta.env.DEV` and Tauri is absent; never part of a build.
 *
 * Scenarios, as query parameters before the hash (`/?signedIn&update#/`):
 *   signedIn   start signed in           empty    no services or licenses
 *   fail       account calls fail        update   a newer version exists
 *   nokey      updates cannot install    approve=N  login completes on poll N
 *   deny       login is refused          theme=light|dark|system
 *   collapsed  collapsed sidebar         native   OS decorations
 *   scale=1.25                           pending  a login already waiting
 *   noprofile  signed in, profile unreachable until Retry has failed twice
 *   traycheck  the tray's "Check for updates" fires after two seconds
 * Tools, sync and notifications:
 *   notools    no tool declarations       synced      web sync already on
 *   reconsent  a tool needs consent again webless     the server has no sync routes
 *   paused     heartbeat off since a sign-out         quiet  no notifications
 * Updates (with `update`):
 *   autoupdate  installing by itself      autofail    that did not take effect
 *   deb         password wording          windows     installs on restart
 * Discover and tools have their own list in mock-tools.ts.
 * Console (not installed unless said):
 *   twc        twc is installed                       norelease   nothing published
 *   badsig     the download fails its signature       noconsole   no build for this computer
 */
import { emit } from '@tauri-apps/api/event'
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'

import type {
    AuthStatus,
    Holding,
    LogEntry,
    Notification,
    NotificationList,
    Overview,
    PendingLogin,
    Settings,
    ToolData,
    User,
} from '../lib/ipc/schemas'
import { consoleCommands } from './mock-console'
import { toolCommands } from './mock-tools'

const DEFAULTS: Settings = {
    theme: 'dark',
    uiScale: 1,
    reduceMotion: false,
    closeToTray: false,
    startMinimized: false,
    rememberWindow: true,
    nativeDecorations: false,
    alwaysOnTop: false,
    sidebarCollapsed: false,
    sidebarClosedGroups: [],
    autoCheckUpdates: true,
    autoInstallUpdates: false,
    updateChannel: 'stable',
    logging: true,
}

const USER: User = {
    id: 'u_1',
    name: 'Jordan Reyes',
    username: 'jreyes',
    email: 'jordan@example.com',
    avatar: null,
    role: 'USER',
}

const PENDING: PendingLogin = {
    userCode: 'KQ7F-M2XD',
    verificationUri: 'https://central.tekworks.net/app/authorize',
    verificationUriComplete: 'https://central.tekworks.net/app/authorize?code=KQ7F-M2XD',
    expiresIn: 600,
    interval: 5,
}

const day = 86_400_000
const at = (days: number) => new Date(Date.now() + days * day).toISOString()

function holding(id: string, over: Partial<Holding>): Holding {
    return {
        id,
        createdAt: at(-200),
        moduleName: 'Hosting',
        productName: 'Web Hosting',
        planName: 'Standard',
        granted: false,
        status: 'active',
        paidThrough: at(21),
        termUnit: 'MONTH',
        termCount: 1,
        autoRenew: true,
        renewalPriceCents: 1500,
        tier: null,
        seats: null,
        keyHint: null,
        lastRenewalError: null,
        activations: [],
        ...over,
    }
}

const activation = (id: string, hostname: string, revoked = false) => ({
    id,
    hostname,
    clientVersion: '1.4.2',
    createdAt: at(-90),
    lastSeenAt: at(revoked ? -40 : -0.01),
    revoked,
})

const SERVICES: Holding[] = [
    holding('s1', { tier: 'Pro', planName: 'Monthly' }),
    holding('s2', {
        productName: 'Object Storage',
        status: 'grace',
        paidThrough: at(-2),
        lastRenewalError: 'Insufficient balance.',
        renewalPriceCents: 900,
    }),
    holding('s3', {
        productName: 'Managed Monitoring',
        moduleName: 'Monitoring',
        status: 'expired',
        paidThrough: at(-60),
        autoRenew: false,
        termCount: 3,
    }),
]

const LICENSES: Holding[] = [
    holding('l1', {
        productName: 'Backup Agent',
        moduleName: 'Licensing',
        planName: 'Team, yearly',
        termUnit: 'YEAR',
        renewalPriceCents: 12000,
        paidThrough: at(240),
        seats: 5,
        keyHint: '····-9F3A',
        activations: [
            activation('a1', 'web01.example.net'),
            activation('a2', 'db-02'),
            activation('a3', 'old-box', true),
        ],
    }),
    holding('l2', {
        productName: 'Report Builder',
        moduleName: 'Licensing',
        planName: 'Lifetime',
        status: 'permanent',
        granted: true,
        paidThrough: null,
        termUnit: null,
        termCount: null,
        autoRenew: false,
        renewalPriceCents: null,
        seats: 1,
        keyHint: '····-17C0',
    }),
    holding('l3', {
        productName: 'Relay',
        moduleName: 'Licensing',
        status: 'disabled',
        autoRenew: false,
    }),
]

const LOGS: LogEntry[] = [
    { time: at(-0.001), level: 'info', message: 'Update check: no newer release.' },
    { time: at(-0.01), level: 'security', message: 'Signed in; refresh token stored.' },
    { time: at(-0.2), level: 'warn', message: 'No system tray is available.' },
    { time: at(-1), level: 'error', message: 'Request failed: connection timed out.' },
    { time: at(-1.1), level: 'info', message: 'TekWorks 0.1.0 started.' },
]

const SAMPLE_TYPES = [
    {
        id: 'latency',
        name: 'Latency',
        description:
            'Round-trip time in milliseconds to each host you add, with the host name.',
    },
    {
        id: 'loss',
        name: 'Lost probes',
        description: 'Percentage of probes with no reply, per host.',
    },
]
const ALERT_TYPE = {
    id: 'alerts',
    name: 'Alerts',
    description:
        'The title, message, severity and time of each alert this tool raises, so TekWorks can show it on the website and may email you.',
}

function sampleTools(synced: boolean, reconsent: boolean, paused: boolean): ToolData[] {
    const sync: ToolData['sync'] = {
        status: reconsent ? 'needsConsent' : synced ? 'on' : 'off',
        enabled: synced && !reconsent ? ['latency', 'alerts'] : [],
        consentedAt: synced ? at(-12) : null,
        reason: reconsent ? 'What this tool sends has changed.' : null,
        queued: synced ? 14 : 0,
        heartbeat: synced && !reconsent ? (paused ? 'paused' : 'on') : 'none',
        webRecordCount: synced || reconsent ? 1284 : null,
        hasWebCopy: synced || reconsent,
        pendingOff: false,
    }
    const web: ToolData = {
        id: 'dev-sample',
        name: 'Sample monitor',
        description: 'Development stand-in with web support.',
        installed: true,
        sample: true,
        muted: false,
        dataTypes: [
            ...SAMPLE_TYPES.map((t, i) => ({
                ...t,
                syncable: true,
                localCount: i ? 288 : 1440,
            })),
            { ...ALERT_TYPE, syncable: true, localCount: null },
        ],
        recordCount: 1728,
        oldestAt: at(-6),
        retentionDays: 30,
        webSupport: true,
        sync,
        coverage: { since: at(-1), gaps: [{ from: at(-0.5), to: at(-0.37) }] },
    }
    return [
        web,
        {
            ...web,
            id: 'dev-sample-local',
            name: 'Sample local tool',
            description: 'Development stand-in that never leaves this computer.',
            dataTypes: SAMPLE_TYPES.map((t) => ({
                ...t,
                syncable: false,
                localCount: 40,
            })),
            recordCount: 80,
            retentionDays: 7,
            webSupport: false,
            sync: {
                ...sync,
                status: 'unsupported',
                enabled: [],
                consentedAt: null,
                reason: null,
                queued: 0,
                heartbeat: 'none',
                webRecordCount: null,
                hasWebCopy: false,
            },
            coverage: { since: null, gaps: [] },
        },
    ]
}

function note(id: string, over: Partial<Notification>): Notification {
    return {
        id,
        source: 'local',
        createdAt: at(-0.01),
        category: 'tool',
        severity: 'warning',
        title: 'example.net is slow',
        body: 'Latency above 200 ms for 5 minutes.',
        toolId: 'dev-sample',
        toolName: 'Sample monitor',
        canOpen: false,
        read: false,
        muted: false,
        ...over,
    }
}

const NOTIFICATIONS: Notification[] = [
    note('local:1', {}),
    note('web:2', {
        source: 'web',
        category: 'renewal',
        severity: 'info',
        title: 'Web Hosting renews in 3 days',
        body: 'Your balance covers the renewal.',
        toolId: null,
        toolName: null,
        canOpen: true,
        createdAt: at(-0.2),
    }),
    note('web:3', {
        source: 'web',
        category: 'tool',
        severity: 'critical',
        title: 'db-02 stopped reporting',
        body: 'Sample monitor has been silent for 20 minutes.',
        toolId: null,
        toolName: null,
        canOpen: true,
        createdAt: at(-1),
        read: true,
    }),
    note('local:4', {
        severity: 'info',
        title: 'Updated to 0.1.0',
        body: 'TekWorks Central is now running the new version.',
        toolId: null,
        toolName: null,
        createdAt: at(-2),
        read: true,
    }),
]

export function installMock(): void {
    const query = new URLSearchParams(window.location.search)
    const has = (name: string) => query.has(name)

    let settings: Settings = {
        ...DEFAULTS,
        theme: (query.get('theme') as Settings['theme'] | null) ?? 'dark',
        uiScale: Number(query.get('scale') ?? 1),
        sidebarCollapsed: has('collapsed'),
        nativeDecorations: has('native'),
    }
    let profileFailures = has('noprofile') ? 2 : 0
    let auth: AuthStatus = {
        signedIn: has('signedIn') || has('noprofile'),
        user: has('signedIn') && !has('noprofile') ? USER : null,
        pending: has('pending') ? PENDING : null,
    }
    let autostart = false
    let tools = has('notools')
        ? []
        : sampleTools(has('synced') || has('paused'), has('reconsent'), has('paused'))
    let webMuted = false
    let notifications = has('quiet') ? [] : [...NOTIFICATIONS]

    const overview = (): Overview => ({
        deviceId: '7d9f6c1e-1b1f-4d2a-9a52-2f1c5a3b9e10',
        deviceName: 'workstation',
        accountId: auth.signedIn ? USER.id : null,
        web: has('webless') ? 'unavailable' : 'available',
        serverRetentionDays: has('webless') ? null : 90,
        webMuted,
        tools,
    })
    const visible = (): NotificationList => {
        const items = notifications.filter((n) => auth.signedIn || n.source === 'local')
        return { items, unread: items.filter((n) => !n.read && !n.muted).length }
    }
    const change = (id: unknown, edit: (tool: ToolData) => Partial<ToolData>) => {
        tools = tools.map((t) => (t.id === id ? { ...t, ...edit(t) } : t))
        return overview()
    }
    const setSync = (id: unknown, sync: Partial<ToolData['sync']>) =>
        change(id, (t) => ({ sync: { ...t.sync, ...sync } }))
    const unavailable = () => {
        if (has('webless')) {
            // eslint-disable-next-line @typescript-eslint/only-throw-error -- Rust's error shape
            throw {
                code: 'unavailable',
                message: 'Web sync is not available on this server yet.',
            }
        }
    }
    let logs = [...LOGS]
    let polls = 0

    const page = (items: Holding[], cursor: unknown) => {
        if (has('fail')) {
            // eslint-disable-next-line @typescript-eslint/only-throw-error -- Rust's error shape
            throw { code: 'network', message: 'Could not reach TekWorks.' }
        }
        if (has('empty')) return { items: [], nextCursor: null }
        return cursor
            ? { items: items.map((h) => ({ ...h, id: `${h.id}-2` })), nextCursor: null }
            : { items, nextCursor: 'next' }
    }

    const signIn = () => {
        auth = { signedIn: true, user: USER, pending: null }
        void emit('auth-changed', auth)
    }

    const commands: Record<string, (args: Record<string, unknown>) => unknown> = {
        ...toolCommands(query, () => auth.signedIn),
        ...consoleCommands(query),
        app_info: () => ({
            version: '0.1.0',
            platform: 'linux',
            arch: 'x86_64',
            apiBase: 'https://central.tekworks.net',
            debug: has('dev'),
            updateBehaviour: has('windows')
                ? 'onRestart'
                : has('deb')
                  ? 'password'
                  : 'inPlace',
        }),
        auth_status: () => auth,
        auth_login_start: () => {
            polls = 0
            auth = { signedIn: false, user: null, pending: PENDING }
            return PENDING
        },
        auth_login_poll: () => {
            polls += 1
            if (has('deny')) {
                auth = { signedIn: false, user: null, pending: null }
                return { status: 'denied', user: null }
            }
            if (polls < Number(query.get('approve') ?? Infinity)) {
                return { status: 'pending', user: null }
            }
            signIn()
            return { status: 'complete', user: USER }
        },
        auth_login_cancel: () => {
            auth = { ...auth, pending: null }
            return null
        },
        auth_open_verification: () => null,
        auth_logout: () => {
            auth = { signedIn: false, user: null, pending: null }
            return null
        },
        account_me: () => {
            page([], null)
            if (profileFailures > 0) {
                profileFailures -= 1
                // eslint-disable-next-line @typescript-eslint/only-throw-error -- Rust's error shape
                throw { code: 'network', message: 'Could not reach TekWorks.' }
            }
            if (auth.signedIn && !auth.user) {
                auth = { ...auth, user: USER }
                void emit('auth-changed', auth)
            }
            return { user: USER, balanceCents: 4250 }
        },
        account_services: (args) => page(SERVICES, args.cursor),
        account_licenses: (args) => page(LICENSES, args.cursor),
        open_site: () => null,
        settings_get: () => settings,
        settings_patch: (args) => {
            settings = { ...settings, ...(args.patch as Partial<Settings>) }
            return settings
        },
        settings_reset: () => (settings = { ...DEFAULTS }),
        autostart_get: () => autostart,
        autostart_set: (args) => (autostart = args.enabled === true),
        update_check: () => ({
            currentVersion: '0.1.0',
            available: has('update'),
            version: has('update') ? '0.2.0' : null,
            notes: has('update')
                ? '- First tool in the sidebar\n- Faster account loading\n- Fixes for window restore on Linux'
                : null,
            date: has('update') ? at(-3) : null,
            canInstall: !has('nokey'),
            reason: has('nokey') ? 'This build has no update signing key.' : null,
            dismissed: false,
            auto: has('autofail') ? 'blocked' : has('autoupdate') ? 'installing' : 'none',
        }),
        update_dismiss: () => null,
        data_overview: overview,
        data_set_retention: (args) =>
            change(args.toolId, () => ({ retentionDays: Number(args.days) })),
        data_delete_local: (args) => {
            notifications = notifications.filter((n) => n.toolId !== args.toolId)
            return change(args.toolId, () => ({ recordCount: 0, oldestAt: null }))
        },
        data_delete_web: (args) =>
            setSync(args.toolId, {
                status: 'off',
                enabled: [],
                heartbeat: 'none',
                hasWebCopy: false,
                webRecordCount: null,
                reason: null,
                queued: 0,
            }),
        sync_refresh: overview,
        sync_consent_prompt: (args) => {
            unavailable()
            return {
                toolId: args.toolId,
                toolName:
                    tools.find((t) => t.id === args.toolId)?.name ?? String(args.toolId),
                declarationVersion: 1,
                accountId: USER.id,
                deviceName: 'workstation',
                dataTypes: [...SAMPLE_TYPES, ALERT_TYPE],
                retentionDays: 90,
                heartbeatSec: 300,
            }
        },
        sync_consent_accept: (args) =>
            setSync(args.toolId, {
                status: 'on',
                enabled: args.enabled as string[],
                consentedAt: at(0),
                reason: null,
                heartbeat: 'on',
                hasWebCopy: true,
                webRecordCount: 0,
            }),
        sync_turn_off: (args) =>
            change(args.toolId, (t) => {
                const enabled = args.dataType
                    ? t.sync.enabled.filter((id) => id !== args.dataType)
                    : []
                return {
                    sync: {
                        ...t.sync,
                        enabled,
                        status: enabled.length ? 'on' : 'off',
                        heartbeat: enabled.length ? t.sync.heartbeat : 'none',
                        reason: null,
                        queued: 0,
                    },
                }
            }),
        sync_resume_heartbeat: (args) => setSync(args.toolId, { heartbeat: 'on' }),
        notifications_list: visible,
        notifications_refresh: visible,
        notifications_mark_read: (args) => {
            const ids = args.ids as string[] | null
            notifications = notifications.map((n) =>
                !ids || ids.includes(n.id) ? { ...n, read: true } : n
            )
            void emit('notifications-changed')
            return visible()
        },
        notifications_open: () => null,
        notifications_set_muted: (args) => {
            if (args.toolId === null) {
                webMuted = args.muted === true
                return overview()
            }
            return change(args.toolId, () => ({ muted: args.muted === true }))
        },
        dev_sample_run: (args) => {
            if (args.alert === true) {
                notifications = [
                    note(`local:${Date.now()}`, { createdAt: at(0) }),
                    ...notifications,
                ]
                void emit('notifications-changed')
            }
            change(args.toolId, (t) => ({ recordCount: t.recordCount + 6 }))
            return null
        },
        update_install: () => null,
        app_restart: () => null,
        logs_read: (args) => logs.slice(0, Number(args.limit)),
        logs_clear: () => {
            logs = []
            return null
        },
    }

    mockWindows('main')
    mockIPC(
        (command, args) => {
            if (command.startsWith('plugin:'))
                return command.endsWith('is_maximized') ? false : null
            const handler = commands[command]
            if (!handler) throw new Error(`mock: unknown command ${command}`)
            return handler((args ?? {}) as Record<string, unknown>)
        },
        { shouldMockEvents: true }
    )

    if (has('traycheck')) setTimeout(() => void emit('check-updates'), 2000)
}
