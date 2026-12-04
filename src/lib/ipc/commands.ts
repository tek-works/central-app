/** One function per command in docs/contract.md, and one per event. */
import { z } from 'zod'

import { call, subscribe } from '.'
import {
    appInfoSchema,
    articlePageSchema,
    articleSchema,
    catalogueToolDetailSchema,
    catalogueToolPageSchema,
    consoleOutputSchema,
    consoleResultSchema,
    consoleStatusSchema,
    installedToolsSchema,
    installPlanSchema,
    toolEventSchema,
    toolSessionSchema,
    toolSyncRequestSchema,
    authStatusSchema,
    consentPromptSchema,
    holdingPageSchema,
    logEntrySchema,
    loginPollSchema,
    meSchema,
    notificationListSchema,
    overviewSchema,
    pendingLoginSchema,
    routeSchema,
    settingsSchema,
    updateAutoSchema,
    updateProgressSchema,
    updateStatusSchema,
    type AuthStatus,
    type ConsoleOutput,
    type Settings,
    type SitePage,
    type ToolEvent,
    type UpdateAuto,
    type UpdateProgress,
} from './schemas'

const none = z.null()

export const ipc = {
    appInfo: () => call('app_info', appInfoSchema),
    authStatus: () => call('auth_status', authStatusSchema),
    authLoginStart: () => call('auth_login_start', pendingLoginSchema),
    authLoginPoll: () => call('auth_login_poll', loginPollSchema),
    authLoginCancel: () => call('auth_login_cancel', none),
    authOpenVerification: () => call('auth_open_verification', none),
    authLogout: () => call('auth_logout', none),
    accountMe: () => call('account_me', meSchema),
    accountServices: (cursor: string | null) =>
        call('account_services', holdingPageSchema, { cursor }),
    accountLicenses: (cursor: string | null) =>
        call('account_licenses', holdingPageSchema, { cursor }),
    openSite: (page: SitePage) => call('open_site', none, { page }),
    settingsGet: () => call('settings_get', settingsSchema),
    settingsPatch: (patch: Partial<Settings>) =>
        call('settings_patch', settingsSchema, { patch }),
    settingsReset: () => call('settings_reset', settingsSchema),
    autostartGet: () => call('autostart_get', z.boolean()),
    autostartSet: (enabled: boolean) => call('autostart_set', z.boolean(), { enabled }),
    updateCheck: () => call('update_check', updateStatusSchema),
    updateInstall: () => call('update_install', none),
    appRestart: () => call('app_restart', none),
    logsRead: (limit: number) => call('logs_read', z.array(logEntrySchema), { limit }),
    logsClear: () => call('logs_clear', none),
    updateDismiss: (version: string) => call('update_dismiss', none, { version }),

    dataOverview: () => call('data_overview', overviewSchema),
    dataSetRetention: (toolId: string, days: number) =>
        call('data_set_retention', overviewSchema, { toolId, days }),
    dataDeleteLocal: (toolId: string) =>
        call('data_delete_local', overviewSchema, { toolId }),
    dataDeleteWeb: (toolId: string) =>
        call('data_delete_web', overviewSchema, { toolId }),
    syncRefresh: () => call('sync_refresh', overviewSchema),
    syncConsentPrompt: (toolId: string) =>
        call('sync_consent_prompt', consentPromptSchema, { toolId }),
    syncConsentAccept: (args: {
        toolId: string
        declarationVersion: number
        accountId: string
        enabled: string[]
    }) => call('sync_consent_accept', overviewSchema, args),
    syncTurnOff: (toolId: string, dataType: string | null) =>
        call('sync_turn_off', overviewSchema, { toolId, dataType }),
    syncResumeHeartbeat: (toolId: string) =>
        call('sync_resume_heartbeat', overviewSchema, { toolId }),
    notificationsList: () => call('notifications_list', notificationListSchema),
    notificationsRefresh: () => call('notifications_refresh', notificationListSchema),
    notificationsMarkRead: (ids: string[] | null) =>
        call('notifications_mark_read', notificationListSchema, { ids }),
    notificationsOpen: (id: string) => call('notifications_open', none, { id }),
    notificationsSetMuted: (toolId: string | null, muted: boolean) =>
        call('notifications_set_muted', overviewSchema, { toolId, muted }),
    discoverTools: (cursor: string | null, query: string | null) =>
        call('discover_tools', catalogueToolPageSchema, { cursor, query }),
    discoverTool: (toolId: string) =>
        call('discover_tool', catalogueToolDetailSchema, { toolId }),
    discoverOpenRepo: (toolId: string) => call('discover_open_repo', none, { toolId }),
    discoverArticles: (cursor: string | null) =>
        call('discover_articles', articlePageSchema, { cursor }),
    discoverArticle: (slug: string) => call('discover_article', articleSchema, { slug }),
    discoverOpenArticle: (slug: string) => call('discover_open_article', none, { slug }),

    toolsInstalled: () => call('tools_installed', installedToolsSchema),
    toolsCheckUpdates: () => call('tools_check_updates', installedToolsSchema),
    toolInstallPrepare: (toolId: string, version: string | null) =>
        call('tool_install_prepare', installPlanSchema, { toolId, version }),
    toolInstallConfirm: (planId: string, permissions: string[]) =>
        call('tool_install_confirm', installedToolsSchema, { planId, permissions }),
    toolInstallCancel: (planId: string) => call('tool_install_cancel', none, { planId }),
    toolSetEnabled: (toolId: string, enabled: boolean) =>
        call('tool_set_enabled', installedToolsSchema, { toolId, enabled }),
    toolUninstall: (args: {
        toolId: string
        deleteLocalData: boolean
        deleteWebData: boolean
    }) => call('tool_uninstall', installedToolsSchema, args),
    toolOpen: (toolId: string) => call('tool_open', toolSessionSchema, { toolId }),
    toolClose: (sessionId: string) => call('tool_close', none, { sessionId }),
    /** The result is whatever the method returns; it only goes back to the frame. */
    toolCall: (sessionId: string, method: string, params: object | null) =>
        call('tool_call', z.unknown(), { sessionId, method, params }),
    /** Debug builds only. */
    devToolLoad: () => call('dev_tool_load', installPlanSchema.nullable()),
    devToolReload: (toolId: string) =>
        call('dev_tool_reload', installedToolsSchema, { toolId }),

    consoleStatus: () => call('console_status', consoleStatusSchema),
    consoleInstall: () => call('console_install', consoleStatusSchema),
    consoleRun: (line: string) => call('console_run', consoleResultSchema, { line }),
    consoleCancel: () => call('console_cancel', none),

    /** Debug builds only. */
    devSampleRun: (toolId: string, alert: boolean) =>
        call('dev_sample_run', none, { toolId, alert }),
}

export const events = {
    authChanged: (on: (status: AuthStatus) => void) =>
        subscribe('auth-changed', authStatusSchema, on),
    deepLink: (on: () => void) => subscribe('deep-link', z.unknown(), () => on()),
    checkUpdates: (on: () => void) => subscribe('check-updates', z.unknown(), () => on()),
    settingsChanged: (on: (settings: Settings) => void) =>
        subscribe('settings-changed', settingsSchema, on),
    navigate: (on: (route: z.infer<typeof routeSchema>) => void) =>
        subscribe('navigate', routeSchema, on),
    notificationsChanged: (on: () => void) =>
        subscribe('notifications-changed', z.unknown(), () => on()),
    dataChanged: (on: () => void) => subscribe('data-changed', z.unknown(), () => on()),
    toolsChanged: (on: () => void) => subscribe('tools-changed', z.unknown(), () => on()),
    toolMonitorsChanged: (on: () => void) =>
        subscribe('tool-monitors-changed', z.unknown(), () => on()),
    toolEvent: (on: (event: ToolEvent) => void) =>
        subscribe('tool-event', toolEventSchema, on),
    toolSyncRequest: (on: (request: { toolId: string }) => void) =>
        subscribe('tool-sync-request', toolSyncRequestSchema, on),
    updateProgress: (on: (progress: UpdateProgress) => void) =>
        subscribe('update-progress', updateProgressSchema, on),
    updateAuto: (on: (event: UpdateAuto) => void) =>
        subscribe('update-auto', updateAutoSchema, on),
    consoleOutput: (on: (output: ConsoleOutput) => void) =>
        subscribe('console-output', consoleOutputSchema, on),
}
