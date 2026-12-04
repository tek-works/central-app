import { ArrowLeft, ExternalLink } from 'lucide-react'
import { useState } from 'react'
import { Link, useParams } from 'react-router'

import { LoadFailure } from '~/components/load-failure'
import { Markdown } from '~/components/markdown'
import { PermissionList } from '~/components/permission-list'
import { PremiumBadge } from '~/components/tool-badges'
import { ToolButtons } from '~/components/tool-buttons'
import { ToolIcon } from '~/components/tool-icon'
import { Badge, Button, Loading, Notice, Page, Row, Section } from '~/components/ui'
import { useAuth } from '~/lib/auth/context'
import { formatDate } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { CatalogueToolDetail, InstalledTool } from '~/lib/ipc/schemas'
import { disabledText, formatBytes, installBlock } from '~/lib/tools/describe'
import { useDiscoverTool, useDiscoverTools, useInstalledTools } from '~/lib/tools/queries'

const BACK =
    'inline-flex items-center gap-1 text-xs font-semibold text-fg-muted hover:text-fg'

function Header({
    name,
    summary,
    meta,
    icon,
    addon,
    badges,
    actions,
}: {
    name: string
    summary: string
    meta: string
    icon: string | null
    addon: boolean
    badges: React.ReactNode
    actions: React.ReactNode
}) {
    return (
        <div className="flex flex-wrap items-start gap-3">
            <span className="flex size-12 shrink-0 items-center justify-center rounded-xl bg-surface-2 text-fg-muted">
                <ToolIcon src={icon} addon={addon} className="size-6" />
            </span>
            <div className="min-w-56 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-base">{name}</h2>
                    {badges}
                </div>
                <p className="selectable text-xs text-fg-muted">{summary}</p>
                <p className="text-xs text-fg-dim">{meta}</p>
            </div>
            {actions}
        </div>
    )
}

/** Catalogue add-ons made for this tool, from the first page of the catalogue. */
function Addons({ toolId }: { toolId: string }) {
    const list = useDiscoverTools(null)
    const installed = useInstalledTools().data
    const addons = list.data?.pages
        .flatMap((page) => page.items)
        .filter((tool) => tool.addonFor === toolId)
    if (!addons?.length) return null

    return (
        <Section title="Add-ons">
            {addons.map((addon) => (
                <Row
                    key={addon.id}
                    label={
                        <Link
                            to={`/discover/tools/${addon.id}`}
                            className="hover:text-brand hover:underline"
                        >
                            {addon.name}
                        </Link>
                    }
                    hint={addon.summary}
                >
                    {addon.access === 'premium' && <PremiumBadge />}
                    <ToolButtons
                        catalogue={addon}
                        installed={installed?.find((other) => other.id === addon.id)}
                    />
                </Row>
            ))}
        </Section>
    )
}

function Detail({
    tool,
    installed,
}: {
    tool: CatalogueToolDetail
    installed?: InstalledTool
}) {
    const { signedIn } = useAuth()
    const [failed, setFailed] = useState<string | null>(null)
    const blocked = installBlock(tool, signedIn)
    const off = installed ? disabledText(installed) : null

    return (
        <>
            <Header
                name={tool.name}
                summary={tool.summary}
                meta={`${tool.author} · version ${tool.latest.version} · ${formatBytes(tool.latest.size)} · ${formatDate(tool.latest.releasedAt)}`}
                icon={tool.iconUrl}
                addon={tool.addonFor !== null}
                badges={
                    <>
                        {tool.access === 'premium' && <PremiumBadge />}
                        {installed && (
                            <Badge tone="success">Installed {installed.version}</Badge>
                        )}
                    </>
                }
                actions={
                    <ToolButtons catalogue={tool} installed={installed} withUninstall />
                }
            />
            {blocked && (!installed || tool.updateAvailable) && (
                <Notice tone="warning">{blocked}</Notice>
            )}
            {off && <Notice tone="warning">{off}</Notice>}
            {tool.addonFor !== null && (
                <p className="text-xs text-fg-muted">
                    This is an add-on for{' '}
                    <Link
                        to={`/discover/tools/${tool.addonFor}`}
                        className="font-semibold text-brand hover:underline"
                    >
                        {tool.addonForName ?? tool.addonFor}
                    </Link>
                    . While it is on it runs inside that tool and shares its data.
                    {tool.addonForName === null && ' Install that tool first.'}
                </p>
            )}
            <Markdown>{tool.description}</Markdown>
            <section className="flex flex-col gap-1.5">
                <h2 className="text-[0.6875rem] tracking-[0.14em] text-fg-dim uppercase">
                    Permissions
                </h2>
                <PermissionList permissions={tool.latest.permissions} />
            </section>
            {tool.addonFor === null && <Addons toolId={tool.id} />}
            <Section
                title="Versions"
                actions={
                    tool.hasRepo && (
                        <Button
                            variant="ghost"
                            icon={ExternalLink}
                            onClick={() => {
                                setFailed(null)
                                ipc.discoverOpenRepo(tool.id).catch((err: unknown) =>
                                    setFailed(messageOf(err))
                                )
                            }}
                        >
                            Source repository
                        </Button>
                    )
                }
            >
                {tool.versions.map((version) => (
                    <Row
                        key={version.version}
                        label={`${version.version} · ${formatDate(version.releasedAt)}`}
                        hint={
                            <span className="selectable whitespace-pre-line">
                                {version.notes || 'No notes.'}
                            </span>
                        }
                    />
                ))}
            </Section>
            {failed && <Notice tone="danger">{failed}</Notice>}
        </>
    )
}

/** What is known locally, for a tool the catalogue cannot answer for. */
function Local({ tool }: { tool: InstalledTool }) {
    const off = disabledText(tool)
    return (
        <>
            <Header
                name={tool.name}
                summary={tool.summary}
                meta={`${tool.author} · installed version ${tool.version}`}
                icon={tool.icon}
                addon={tool.addonFor !== null}
                badges={tool.dev && <Badge tone="warning">Developer folder</Badge>}
                actions={<ToolButtons installed={tool} withUninstall />}
            />
            {off && <Notice tone="warning">{off}</Notice>}
            <section className="flex flex-col gap-1.5">
                <h2 className="text-[0.6875rem] tracking-[0.14em] text-fg-dim uppercase">
                    Permissions
                </h2>
                <PermissionList permissions={tool.permissions} />
            </section>
        </>
    )
}

function Body({ id }: { id: string }) {
    const query = useDiscoverTool(id)
    const installed = useInstalledTools().data?.find((tool) => tool.id === id)

    if (query.data) return <Detail tool={query.data} installed={installed} />
    if (!query.isError) return <Loading />
    return (
        <>
            {installed && <Local tool={installed} />}
            <LoadFailure error={query.error} onRetry={() => void query.refetch()} />
        </>
    )
}

export function ToolDetail() {
    const id = useParams().id ?? ''
    return (
        <Page
            title="Discover"
            actions={
                <Link to="/discover" className={BACK}>
                    <ArrowLeft aria-hidden className="size-3.5" />
                    All tools
                </Link>
            }
        >
            <Body key={id} id={id} />
        </Page>
    )
}
