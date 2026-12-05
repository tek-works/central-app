/** Installed tools and their updates, in Settings. */
import { useMutation } from '@tanstack/react-query'
import { RefreshCw } from 'lucide-react'
import { Link } from 'react-router'

import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import { useToolActions } from '~/lib/tools/actions'
import { useInstalledTools, useToolsChanged } from '~/lib/tools/queries'
import { Badge, Button, Notice, Row, Section } from './ui'

export function ToolUpdates() {
    const tools = useInstalledTools().data
    const changed = useToolsChanged()
    const actions = useToolActions()
    const check = useMutation({
        mutationFn: () => ipc.toolsCheckUpdates(true),
        // Partly checked is still news.
        onSettled: (installed) => changed(installed),
    })
    if (!tools?.length) return null
    const waiting = tools.filter((tool) => tool.updateVersion !== null)

    return (
        <>
            <Section
                title="Tools"
                actions={
                    <Button
                        icon={RefreshCw}
                        busy={check.isPending}
                        onClick={() => check.mutate()}
                    >
                        Check for updates
                    </Button>
                }
            >
                {waiting.map((tool) => (
                    <Row
                        key={tool.id}
                        label={
                            <Link
                                to={`/tools/${tool.id}/settings`}
                                className="hover:text-brand hover:underline"
                            >
                                {tool.name}
                            </Link>
                        }
                        hint={`Version ${tool.version} to ${tool.updateVersion}`}
                    >
                        <Button
                            variant="primary"
                            busy={actions.busy === tool.id}
                            disabled={!!actions.busy}
                            onClick={() => actions.install(tool.id)}
                        >
                            Update
                        </Button>
                    </Row>
                ))}
                {waiting.length === 0 && (
                    <Row label="Installed tools">
                        <Badge tone="success">
                            {check.isSuccess ? 'Up to date' : 'No updates found'}
                        </Badge>
                    </Row>
                )}
            </Section>
            {check.error && <Notice tone="danger">{messageOf(check.error)}</Notice>}
        </>
    )
}
