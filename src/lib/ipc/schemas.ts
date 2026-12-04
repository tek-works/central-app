/**
 * Everything that crosses the bridge, as zod schemas. The shapes are those of
 * docs/contract.md; change that first.
 */
import { z } from 'zod'

export const ipcErrorSchema = z.object({ code: z.string(), message: z.string() })

export const appInfoSchema = z.object({
    version: z.string(),
    platform: z.enum(['linux', 'windows', 'macos', 'android', 'ios']),
    arch: z.string(),
    apiBase: z.string(),
    debug: z.boolean(),
    updateBehaviour: z.enum(['inPlace', 'password', 'onRestart']),
})

export const userSchema = z.object({
    id: z.string(),
    name: z.string().nullable(),
    username: z.string().nullable(),
    email: z.string().nullable(),
    avatar: z.string().nullable(),
    role: z.enum(['ADMIN', 'STAFF', 'CONTRIBUTOR', 'SALES', 'USER']),
})

export const pendingLoginSchema = z.object({
    userCode: z.string(),
    verificationUri: z.string(),
    verificationUriComplete: z.string(),
    expiresIn: z.number(),
    interval: z.number(),
})

export const authStatusSchema = z.object({
    signedIn: z.boolean(),
    pending: pendingLoginSchema.nullable(),
    user: userSchema.nullable(),
})

export const loginPollSchema = z.object({
    status: z.enum(['pending', 'slowDown', 'complete', 'denied', 'expired']),
    user: userSchema.nullable(),
})

export const meSchema = z.object({ user: userSchema, balanceCents: z.number().int() })

export const activationSchema = z.object({
    id: z.string(),
    hostname: z.string().nullable(),
    clientVersion: z.string().nullable(),
    createdAt: z.string(),
    lastSeenAt: z.string().nullable(),
    revoked: z.boolean(),
})

export const holdingSchema = z.object({
    id: z.string(),
    createdAt: z.string(),
    moduleName: z.string(),
    productName: z.string(),
    planName: z.string(),
    granted: z.boolean(),
    status: z.enum(['active', 'permanent', 'grace', 'expired', 'disabled']),
    paidThrough: z.string().nullable(),
    termUnit: z.enum(['MONTH', 'YEAR']).nullable(),
    termCount: z.number().int().nullable(),
    autoRenew: z.boolean(),
    renewalPriceCents: z.number().int().nullable(),
    tier: z.string().nullable(),
    seats: z.number().int().nullable(),
    keyHint: z.string().nullable(),
    lastRenewalError: z.string().nullable(),
    activations: z.array(activationSchema),
})

export const holdingPageSchema = z.object({
    items: z.array(holdingSchema),
    nextCursor: z.string().nullable(),
})

export const sitePageSchema = z.enum([
    'home',
    'account',
    'billing',
    'services',
    'licenses',
    'store',
    'support',
])

export const settingsSchema = z.object({
    theme: z.enum(['dark', 'light', 'system']),
    uiScale: z.number(),
    reduceMotion: z.boolean(),
    closeToTray: z.boolean(),
    startMinimized: z.boolean(),
    rememberWindow: z.boolean(),
    nativeDecorations: z.boolean(),
    alwaysOnTop: z.boolean(),
    sidebarCollapsed: z.boolean(),
    autoCheckUpdates: z.boolean(),
    autoInstallUpdates: z.boolean(),
    updateChannel: z.enum(['stable', 'beta']),
    logging: z.boolean(),
})

export const updateStatusSchema = z.object({
    currentVersion: z.string(),
    available: z.boolean(),
    version: z.string().nullable(),
    notes: z.string().nullable(),
    date: z.string().nullable(),
    canInstall: z.boolean(),
    reason: z.string().nullable(),
    dismissed: z.boolean(),
    auto: z.enum(['none', 'installing', 'blocked']),
})

export const updateProgressSchema = z.object({
    version: z.string(),
    percent: z.number().nullable(),
})

export const updateAutoSchema = z.object({
    version: z.string(),
    stage: z.enum(['installing', 'failed', 'idle']),
    message: z.string().nullable(),
})

export const logEntrySchema = z.object({
    time: z.string(),
    level: z.enum(['info', 'warn', 'error', 'security']),
    message: z.string(),
})

export const routeSchema = z.enum(['/', '/account/settings', '/notifications'])

export const severitySchema = z.enum(['info', 'warning', 'critical'])

export const notificationSchema = z.object({
    id: z.string(),
    source: z.enum(['local', 'web']),
    createdAt: z.string(),
    category: z.string(),
    severity: severitySchema,
    title: z.string(),
    body: z.string(),
    toolId: z.string().nullable(),
    toolName: z.string().nullable(),
    canOpen: z.boolean(),
    read: z.boolean(),
    muted: z.boolean(),
})

export const notificationListSchema = z.object({
    items: z.array(notificationSchema),
    unread: z.number().int(),
})

export const dataTypeSchema = z.object({
    id: z.string(),
    name: z.string(),
    description: z.string(),
})

export const toolDataSchema = z.object({
    id: z.string(),
    name: z.string(),
    description: z.string(),
    installed: z.boolean(),
    sample: z.boolean(),
    muted: z.boolean(),
    dataTypes: z.array(
        dataTypeSchema.extend({
            syncable: z.boolean(),
            localCount: z.number().int().nullable(),
        })
    ),
    recordCount: z.number().int(),
    oldestAt: z.string().nullable(),
    retentionDays: z.number().int(),
    webSupport: z.boolean(),
    sync: z.object({
        status: z.enum(['unsupported', 'off', 'on', 'needsConsent']),
        enabled: z.array(z.string()),
        consentedAt: z.string().nullable(),
        reason: z.string().nullable(),
        queued: z.number().int(),
        heartbeat: z.enum(['none', 'on', 'paused']),
        webRecordCount: z.number().int().nullable(),
        hasWebCopy: z.boolean(),
        pendingOff: z.boolean(),
    }),
    coverage: z.object({
        since: z.string().nullable(),
        gaps: z.array(z.object({ from: z.string(), to: z.string() })),
    }),
})

export const overviewSchema = z.object({
    deviceId: z.string(),
    deviceName: z.string(),
    accountId: z.string().nullable(),
    web: z.enum(['unknown', 'available', 'unavailable']),
    serverRetentionDays: z.number().int().nullable(),
    webMuted: z.boolean(),
    tools: z.array(toolDataSchema),
})

export const consentPromptSchema = z.object({
    toolId: z.string(),
    toolName: z.string(),
    declarationVersion: z.number().int(),
    accountId: z.string(),
    deviceName: z.string(),
    dataTypes: z.array(dataTypeSchema),
    retentionDays: z.number().int(),
    heartbeatSec: z.number().int().nullable(),
})

export type AppInfo = z.infer<typeof appInfoSchema>
export type User = z.infer<typeof userSchema>
export type PendingLogin = z.infer<typeof pendingLoginSchema>
export type AuthStatus = z.infer<typeof authStatusSchema>
export type LoginPoll = z.infer<typeof loginPollSchema>
export type Me = z.infer<typeof meSchema>
export type Holding = z.infer<typeof holdingSchema>
export type HoldingPage = z.infer<typeof holdingPageSchema>
export type Activation = z.infer<typeof activationSchema>
export type SitePage = z.infer<typeof sitePageSchema>
export type Settings = z.infer<typeof settingsSchema>
export type UpdateStatus = z.infer<typeof updateStatusSchema>
export type LogEntry = z.infer<typeof logEntrySchema>
export type UpdateProgress = z.infer<typeof updateProgressSchema>
export type UpdateAuto = z.infer<typeof updateAutoSchema>
export type Notification = z.infer<typeof notificationSchema>
export type NotificationList = z.infer<typeof notificationListSchema>
export type ToolData = z.infer<typeof toolDataSchema>
export type Overview = z.infer<typeof overviewSchema>
export type ConsentPrompt = z.infer<typeof consentPromptSchema>
