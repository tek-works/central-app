/**
 * Discover, installed tools and the tool frame for the browser mock. All made
 * up. Scenarios (query parameters, with those listed in mock.ts):
 *   installed  two tools and an add-on are installed
 *   offline    the catalogue cannot be reached     nocatalogue  it is empty
 *   dev        debug build: developer folder      syncreq      the tool asks for web sync
 *   leave      the tool navigates its frame away
 */
import { emit } from '@tauri-apps/api/event'

import type {
    Article,
    CatalogueToolDetail,
    InstalledTool,
    InstallPlan,
    PermissionInfo,
} from '../lib/ipc/schemas'

const WORDS: Record<string, [string, string]> = {
    'net.dns': ['Look up names', 'Resolve host names with this computer’s DNS.'],
    'net.tcp': ['Connect to servers', 'Open TCP connections to public addresses.'],
    'net.scan': ['Scan ports', 'Try many ports of a server quickly.'],
    'net.http': ['Make web requests', 'Send HTTP requests to public addresses.'],
    'net.private': [
        'Reach your local network',
        'Use the network permissions on private and local addresses too.',
    ],
    notifications: ['Alert you', 'Raise notifications on this computer.'],
    monitors: [
        'Run checks in the background',
        'Run scheduled checks while TekWorks Central is running.',
    ],
    'files.save': ['Offer files to save', 'Ask you where to save a file it made.'],
}
const perms = (...ids: string[]): PermissionInfo[] =>
    ids.map((id) => ({
        id,
        title: WORDS[id]?.[0] ?? id,
        description: WORDS[id]?.[1] ?? '',
    }))

const day = 86_400_000
const ago = (days: number) => new Date(Date.now() - days * day).toISOString()

const DESCRIPTION = `Checks that your hosts answer, and tells you when one stops.

## What it does

- TCP, DNS and HTTP checks on a schedule you choose
- Keeps the history **on this computer**
- Alerts on changes, including recovery

| Check | Needs |
| --- | --- |
| TCP | Connect to servers |
| HTTP | Make web requests |

See the [documentation](https://example.com/docs) for more. <script>alert('never')</script>

\`\`\`
host: example.com   port: 443
\`\`\`
`

type Seed = {
    id: string
    name: string
    summary: string
    version: string
    permissions: PermissionInfo[]
    access?: 'free' | 'premium'
    addonFor?: string
    hasRepo?: boolean
    minAppVersion?: string
    category?: string
}

const SEEDS: Seed[] = [
    {
        id: 'uptime-check',
        category: 'network/monitoring',
        name: 'Uptime Check',
        summary: 'Watch hosts and web pages, and hear about it when one stops.',
        version: '1.3.0',
        permissions: perms('net.tcp', 'net.http', 'notifications', 'monitors'),
        hasRepo: true,
    },
    {
        id: 'dns-lookup',
        category: 'network/diagnostics',
        name: 'DNS Lookup',
        summary: 'Resolve names and compare the answers.',
        version: '0.4.1',
        permissions: perms('net.dns'),
    },
    {
        id: 'cert-watch',
        category: 'security/certificates',
        name: 'Certificate Watch',
        summary: 'Warns before the certificates of your sites run out.',
        version: '2.0.0',
        permissions: perms('net.http', 'notifications', 'monitors', 'files.save'),
        access: 'premium',
    },
    {
        id: 'uptime-reports',
        name: 'Uptime Reports',
        summary: 'Adds exportable reports to Uptime Check.',
        version: '1.0.0',
        permissions: perms('files.save'),
        addonFor: 'uptime-check',
    },
    {
        id: 'next-thing',
        name: 'Packet Notes',
        summary: 'Needs a newer version of the app.',
        version: '1.0.0',
        permissions: [],
        minAppVersion: '9.0.0',
    },
]

const ARTICLES: Article[] = [
    {
        slug: 'tools-in-tekworks',
        title: 'Tools come to the TekWorks app',
        summary: 'Install small tools, see what each may do, and keep your data local.',
        author: 'TekWorks',
        publishedAt: ago(3),
        imageUrl: null,
        tags: ['release'],
        canOpen: true,
        body: `Tools run in a **sandbox** and only do what you allow.\n\n## Before you install\n\n1. Read the permissions.\n2. Decide whether it may alert you.\n\n> Nothing leaves your computer unless you turn on web sync.\n\nRead more at [our site](https://example.com).`,
    },
    {
        slug: 'reading-a-latency-chart',
        title: 'Reading a latency chart',
        summary: 'What the gaps, spikes and flat lines usually mean.',
        author: 'TekWorks',
        publishedAt: ago(20),
        imageUrl: null,
        tags: ['guide'],
        canOpen: false,
        body: 'A gap means nothing was watching. It is not the same as healthy.',
    },
]

/** A stand-in tool, speaking the frame protocol, including some things it may not. */
const frameDocument = (leave: boolean) => `<!doctype html><meta charset="utf-8">
<style>
 body{margin:0;padding:16px;font:13px/1.5 system-ui;background:#0f161f;color:#e7eff6}
 :root[data-theme=light] body{background:#fff;color:#0e1a26}
 li{margin:2px 0} code{font-family:monospace}
</style>
<h3>Sample tool frame</h3><ul id="log"></ul>
<script>
 const log = (text) => { const li = document.createElement('li'); li.textContent = text; document.getElementById('log').append(li) }
 let n = 0
 const call = (method, params) => parent.postMessage({ tw: 1, id: String(++n), method, params }, '*')
 const names = {}
 addEventListener('message', ({ data }) => {
   if (data.event) {
     if (data.event === 'theme') document.documentElement.dataset.theme = data.data.theme
     log('event ' + data.event + ' ' + JSON.stringify(data.data))
   } else log(names[data.id] + ' -> ' + JSON.stringify(data.ok ? data.result : data.error))
 })
 for (const [method, params] of [['app.info', null], ['storage.kv.set', { key: 'a', value: 1 }], ['auth_logout', null]]) {
   names[String(n + 1)] = method; call(method, params)
 }
 ${leave ? "setTimeout(() => { location.href = 'about:blank' }, 600)" : ''}
</script>`

const fail = (code: string, message: string): never => {
    // eslint-disable-next-line @typescript-eslint/only-throw-error -- Rust's error shape
    throw { code, message }
}

export function toolCommands(
    query: URLSearchParams,
    signedIn: () => boolean
): Record<string, (args: Record<string, unknown>) => unknown> {
    const has = (name: string) => query.has(name)

    const installedFrom = (seed: Seed, version = seed.version): InstalledTool => ({
        id: seed.id,
        name: seed.name,
        version,
        summary: seed.summary,
        author: 'TekWorks',
        icon: null,
        access: seed.access ?? 'free',
        enabled: true,
        disabledReason: null,
        permissions: seed.permissions,
        addonFor: seed.addonFor ?? null,
        addons: [],
        updateVersion: version === seed.version ? null : seed.version,
        dev: false,
        monitors: seed.id === 'uptime-check' ? 3 : 0,
        category: seed.category ?? null,
    })
    const seed = (id: unknown) =>
        SEEDS.find((other) => other.id === id) ?? fail('not_found', 'No such tool.')

    let installed: InstalledTool[] = has('installed')
        ? [
              installedFrom(seed('uptime-check'), '1.2.0'),
              installedFrom(seed('dns-lookup')),
              installedFrom(seed('cert-watch')),
              installedFrom(seed('next-thing')),
              {
                  ...installedFrom(seed('uptime-reports')),
                  enabled: false,
                  disabledReason: 'member',
              },
          ]
        : []
    const plans = new Map<string, InstallPlan>()

    const linked = () =>
        installed.map((tool) => ({
            ...tool,
            addons: installed.filter((a) => a.addonFor === tool.id).map((a) => a.id),
        }))
    const changed = () => {
        void emit('tools-changed')
        return linked()
    }

    const catalogue = (item: Seed): CatalogueToolDetail => {
        const mine = installed.find((tool) => tool.id === item.id)
        const entitled = item.access !== 'premium'
        const version = {
            version: item.version,
            minAppVersion: item.minAppVersion ?? '0.1.0',
            permissions: item.permissions,
            size: 184_320,
            releasedAt: ago(6),
            notes: '- Faster first check\n- Clearer error messages',
        }
        return {
            id: item.id,
            name: item.name,
            summary: item.summary,
            author: 'TekWorks',
            access: item.access ?? 'free',
            entitled,
            addonFor: item.addonFor ?? null,
            addonForName: installed.find((t) => t.id === item.addonFor)?.name ?? null,
            iconUrl: null,
            hasRepo: item.hasRepo ?? false,
            latest: version,
            installedVersion: mine?.version ?? null,
            updateAvailable: !!mine && mine.version !== item.version,
            compatible: !item.minAppVersion,
            canDownload: entitled,
            description: DESCRIPTION,
            versions: [
                version,
                { ...version, version: '0.9.0', releasedAt: ago(90), notes: 'First.' },
            ],
        }
    }

    const reach = () => {
        if (has('offline')) fail('network', 'Could not reach TekWorks.')
    }

    const plan = (item: Seed, dev = false): InstallPlan => {
        const mine = installed.find((tool) => tool.id === item.id)
        const had = new Set(mine?.permissions.map((p) => p.id) ?? [])
        // The pretend update of Uptime Check asks for one thing more.
        if (item.id === 'uptime-check') had.delete('monitors')
        const added = item.permissions.map((p) => p.id).filter((id) => !had.has(id))
        const target = installed.find((tool) => tool.id === item.addonFor)
        const next: InstallPlan = {
            planId: `plan-${item.id}`,
            toolId: item.id,
            name: item.name,
            version: item.version,
            summary: item.summary,
            author: 'TekWorks',
            fromVersion: mine?.version ?? null,
            dev,
            size: 612_000,
            permissions: item.permissions,
            newPermissions: added,
            needsApproval: !mine || added.length > 0,
            addon: item.addonFor
                ? {
                      targetId: item.addonFor,
                      targetName: target?.name ?? item.addonFor,
                      combinedPermissions: [
                          ...(target?.permissions ?? []),
                          ...item.permissions,
                      ],
                  }
                : null,
            addonsAffected: installed
                .filter((tool) => tool.addonFor === item.id)
                .map(({ id, name }) => ({ id, name })),
            dataTypes: [
                {
                    id: 'checks',
                    name: 'Check results',
                    description: 'Whether each host you add answered, and how fast.',
                },
            ],
            webSupport: item.id === 'uptime-check',
            category: item.category ?? null,
        }
        plans.set(next.planId, next)
        return next
    }

    return {
        discover_tools: (args) => {
            reach()
            const q = typeof args.query === 'string' ? args.query.toLowerCase() : ''
            const items = has('nocatalogue')
                ? []
                : SEEDS.filter((s) => `${s.name} ${s.summary}`.toLowerCase().includes(q))
                      .map(catalogue)
                      .map(({ description: _d, versions: _v, ...summary }) => summary)
            return { items, nextCursor: null }
        },
        discover_tool: (args) => {
            reach()
            return catalogue(seed(args.toolId))
        },
        discover_open_repo: () => null,
        discover_articles: () => {
            reach()
            const items = has('nocatalogue')
                ? []
                : ARTICLES.map(({ body: _b, canOpen: _c, ...summary }) => summary)
            return { items, nextCursor: null }
        },
        discover_article: (args) => {
            reach()
            return (
                ARTICLES.find((a) => a.slug === args.slug) ??
                fail('not_found', 'No such article.')
            )
        },
        discover_open_article: () => null,

        tools_installed: linked,
        tools_check_updates: () => {
            reach()
            return linked()
        },
        tool_install_prepare: async (args) => {
            reach()
            const item = seed(args.toolId)
            if (item.access === 'premium') {
                fail(
                    signedIn() ? 'forbidden' : 'unauthorized',
                    'Your account does not include it.'
                )
            }
            await new Promise((resolve) => setTimeout(resolve, 300))
            return plan(item)
        },
        tool_install_confirm: (args) => {
            const next =
                plans.get(String(args.planId)) ??
                fail('not_found', 'That request expired. Try again.')
            plans.delete(next.planId)
            const mine = installedFrom(seed(next.toolId))
            installed = [
                ...installed.filter((tool) => tool.id !== next.toolId),
                { ...mine, dev: next.dev },
            ]
            return changed()
        },
        tool_install_cancel: (args) => {
            plans.delete(String(args.planId))
            return null
        },
        tool_set_enabled: (args) => {
            installed = installed.map((tool) =>
                tool.id === args.toolId
                    ? {
                          ...tool,
                          enabled: args.enabled === true,
                          disabledReason: args.enabled === true ? null : 'member',
                      }
                    : tool
            )
            return changed()
        },
        tool_uninstall: (args) => {
            installed = installed
                .filter((tool) => tool.id !== args.toolId)
                .map((tool) =>
                    tool.addonFor === args.toolId
                        ? { ...tool, enabled: false, disabledReason: 'targetMissing' }
                        : tool
                )
            return changed()
        },
        tool_open: (args) => {
            if (has('syncreq')) {
                setTimeout(
                    () => void emit('tool-sync-request', { toolId: args.toolId }),
                    800
                )
            }
            return {
                sessionId: `session-${String(args.toolId)}-${Date.now()}`,
                toolId: args.toolId,
                url: `data:text/html;charset=utf-8,${encodeURIComponent(frameDocument(has('leave')))}`,
            }
        },
        tool_close: () => null,
        tool_call: (args) => {
            if (args.method === 'app.info') return { version: '0.1.0', platform: 'linux' }
            if (args.method === 'storage.kv.set') return null
            return fail('permission_denied', 'The mock does not do that.')
        },
        dev_tool_load: () =>
            plan(
                {
                    id: 'hello-tool',
                    name: 'Hello Tool',
                    summary: 'An unpacked folder.',
                    version: '0.0.1',
                    permissions: perms('net.dns', 'net.private'),
                },
                true
            ),
        dev_tool_reload: linked,
    }
}
