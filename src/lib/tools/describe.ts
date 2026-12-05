/** What the screens say about a tool, and when a frame has to be replaced. */
import type { CatalogueTool, InstalledTool, ToolEvent, ToolSession } from '../ipc/schemas'

export function disabledText(tool: InstalledTool): string | null {
    if (tool.enabled) return null
    switch (tool.disabledReason) {
        case 'member':
            return 'You turned it off.'
        case 'targetMissing':
            return 'Off until the tool it extends is installed.'
        case 'targetVersion':
            return 'It does not work with the installed version of the tool it extends.'
        case 'access':
            return 'Your account no longer includes it. Its data is kept.'
        case 'appTooOld':
            return 'It needs a newer version of TekWorks Central.'
        case 'broken':
            return 'Its files are damaged. Uninstall it and install it again.'
        default:
            return 'It cannot be used right now.'
    }
}

/** What a tool's engine is doing, for people. */
export const ENGINE_STATES = {
    starting: 'Starting',
    running: 'Running',
    stopped: 'Stopped',
    unsupported: 'Not available for this system',
    failed: 'Could not run',
} as const

/** Why the catalogue's latest version cannot be installed or updated to. */
export function installBlock(tool: CatalogueTool, signedIn: boolean): string | null {
    if (!tool.compatible) {
        return `Needs TekWorks Central ${tool.latest.minAppVersion} or newer.`
    }
    if (tool.canDownload) return null
    if (tool.access !== 'premium') return 'Not available to download.'
    return signedIn
        ? 'Premium. Your account does not include it.'
        : 'Premium. Sign in to check your access.'
}

/**
 * Changes whenever an open frame would now be given something else: another
 * version of the tool or of an add-on, or another set of enabled add-ons.
 */
export function frameKey(tool: InstalledTool, all: readonly InstalledTool[]): string {
    const addons = all
        .filter((other) => other.addonFor === tool.id && other.enabled)
        .map((other) => `${other.id}@${other.version}`)
        .sort()
    return [tool.id, tool.version, ...addons].join('|')
}

/** Whether an event from Rust is one this frame is to be given. */
export function forFrame(event: ToolEvent, session: ToolSession): boolean {
    return (
        event.toolId === session.toolId &&
        (event.sessionId === null || event.sessionId === session.sessionId)
    )
}

export function formatBytes(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}
