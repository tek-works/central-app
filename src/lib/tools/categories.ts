/**
 * Where the sidebar lists installed tools. A tool.json `category` is `group` or
 * `group/sub-group`; the words and icons are the app's, never the package's.
 */
import {
    Activity,
    Cable,
    Code,
    Folder,
    Globe,
    HardDrive,
    Network,
    ShieldCheck,
    Wrench,
    type LucideIcon,
} from 'lucide-react'

import type { InstalledTool } from '~/lib/ipc/schemas'

const OTHER = 'other'

// Maps: an id comes from a package, and `constructor` is a valid one.
const GROUP_ICONS = new Map<string, LucideIcon>([
    ['network', Network],
    ['security', ShieldCheck],
    ['system', HardDrive],
    ['monitoring', Activity],
    ['web', Globe],
    ['developer', Code],
    ['files', Folder],
    ['hardware', Cable],
    ['utilities', Wrench],
])

/** Ids that turning into words would get wrong. */
const NAMES = new Map([
    ['dns', 'DNS'],
    ['ip', 'IP'],
    ['tls', 'TLS'],
    ['http', 'HTTP'],
    ['api', 'API'],
    ['vpn', 'VPN'],
    ['wifi', 'Wi-Fi'],
])

export function categoryName(id: string): string {
    const known = NAMES.get(id)
    if (known) return known

    const words = id
        .split('-')
        .filter(Boolean)
        .map((word) => NAMES.get(word) ?? word)
        .join(' ')
    return words.charAt(0).toUpperCase() + words.slice(1)
}

/** `Network › Diagnostics`. */
export function categoryPath(category: string | null): string {
    return (category ?? OTHER).split('/').map(categoryName).join(' › ')
}

export type ToolSubGroup = {
    /** `group/sub-group`: also how a folded one is remembered. */
    key: string
    name: string
    tools: InstalledTool[]
}

export type ToolGroup = ToolSubGroup & {
    icon: LucideIcon
    /** Sub-groups. `tools` holds only those filed in the group itself. */
    subs: ToolSubGroup[]
}

const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name)

/** Groups and what is in them by name, with Other last. */
export function groupTools(tools: InstalledTool[]): ToolGroup[] {
    const groups = new Map<string, ToolGroup>()

    for (const tool of [...tools].sort(byName)) {
        const [top = OTHER, sub] = (tool.category ?? OTHER).split('/')
        let group = groups.get(top)
        if (!group) {
            group = {
                key: top,
                name: categoryName(top),
                icon: GROUP_ICONS.get(top) ?? Folder,
                tools: [],
                subs: [],
            }
            groups.set(top, group)
        }
        if (!sub) {
            group.tools.push(tool)
            continue
        }
        const key = `${top}/${sub}`
        let child = group.subs.find((other) => other.key === key)
        if (!child) {
            child = { key, name: categoryName(sub), tools: [] }
            group.subs.push(child)
        }
        child.tools.push(tool)
    }
    for (const group of groups.values()) group.subs.sort(byName)

    return [...groups.values()].sort(
        (a, b) => Number(a.key === OTHER) - Number(b.key === OTHER) || byName(a, b)
    )
}
