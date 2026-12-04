/** Plain-words summaries of what the data layer reports. */
import type { ToolData } from '../ipc/schemas'

export function formatDuration(ms: number): string {
    const minutes = Math.max(1, Math.round(ms / 60_000))
    const hours = Math.floor(minutes / 60)
    const rest = minutes % 60
    if (!hours) return `${rest} min`
    return rest ? `${hours} h ${rest} min` : `${hours} h`
}

/** Time nothing was watching must never read as healthy. */
export function describeCoverage({ since, gaps }: ToolData['coverage']): string {
    if (!since) return 'No monitoring recorded.'
    if (!gaps.length) return 'Monitored without gaps.'
    const total = gaps.reduce(
        (sum, gap) => sum + (Date.parse(gap.to) - Date.parse(gap.from)),
        0
    )
    const count = gaps.length === 1 ? '1 gap' : `${gaps.length} gaps`
    return `Not monitored for ${formatDuration(total)} (${count}); app or computer off.`
}

export const RETENTION_CHOICES = [7, 30, 90, 365] as const
