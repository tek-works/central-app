/** What the downloaded, signature-checked package asks for, before it is installed. */
import { categoryPath } from '~/lib/tools/categories'
import { formatBytes } from '~/lib/tools/describe'
import type { InstallPlan } from '~/lib/ipc/schemas'
import { Modal } from './modal'
import { PermissionList } from './permission-list'
import { Badge, Button, Notice } from './ui'

const Heading = ({ children }: { children: string }) => (
    <h3 className="-mb-1.5 text-[0.6875rem] tracking-[0.14em] text-fg-dim uppercase">
        {children}
    </h3>
)

export function InstallDialog({
    plan,
    busy,
    error,
    onApprove,
    onCancel,
}: {
    plan: InstallPlan
    busy: boolean
    error: string | null
    onApprove: () => void
    onCancel: () => void
}) {
    const update = plan.fromVersion !== null
    const verb = update ? 'Update' : 'Install'

    return (
        <Modal
            title={`${verb} ${plan.name}?`}
            onCancel={onCancel}
            footer={
                <>
                    <Button disabled={busy} onClick={onCancel}>
                        Cancel
                    </Button>
                    <Button variant="primary" busy={busy} onClick={onApprove}>
                        {plan.permissions.length
                            ? `Allow and ${verb.toLowerCase()}`
                            : verb}
                    </Button>
                </>
            }
        >
            <p className="text-xs text-fg-muted">
                {plan.summary}
                <span className="mt-1 flex flex-wrap items-center gap-1.5 text-fg-dim">
                    {update
                        ? `Version ${plan.fromVersion} to ${plan.version}`
                        : `Version ${plan.version}`}
                    {` · ${plan.author} · ${formatBytes(plan.size)}`}
                    {plan.dev && <Badge tone="warning">Developer folder, unsigned</Badge>}
                </span>
            </p>
            {/* An add-on is not listed: it runs inside its target. */}
            {!plan.addon && (
                <p className="text-xs text-fg-dim">
                    In the sidebar:{' '}
                    <span className="text-fg-muted">
                        Tools › {categoryPath(plan.category)}
                    </span>
                </p>
            )}

            {plan.engine && (
                <Notice tone="warning">
                    This tool runs a program on this computer, outside the sandbox: it can
                    do anything you can. Install it only if you trust its author.
                    {plan.engine.size > 0 &&
                        ` The program is another ${formatBytes(plan.engine.size)} to download.`}
                    {update && plan.engine.isNew && ' The installed version had none.'}
                </Notice>
            )}

            {plan.addon && (
                <>
                    <p className="text-xs text-fg-muted">
                        This is an add-on. While it is on it runs inside{' '}
                        <strong>{plan.addon.targetName}</strong> and shares its data, and
                        both then have all of the permissions below.
                    </p>
                    <Heading>{`Permissions of ${plan.addon.targetName} with this add-on`}</Heading>
                    <PermissionList
                        permissions={plan.addon.combinedPermissions}
                        added={plan.newPermissions}
                    />
                </>
            )}

            {!plan.addon && (
                <>
                    <Heading>It will be allowed to</Heading>
                    <PermissionList
                        permissions={plan.permissions}
                        added={update ? plan.newPermissions : []}
                    />
                </>
            )}

            {plan.addonsAffected.length > 0 && (
                <p className="text-xs text-fg-muted">
                    These installed add-ons run inside it and get the same permissions:{' '}
                    <strong>{plan.addonsAffected.map((a) => a.name).join(', ')}</strong>.
                </p>
            )}

            {plan.dataTypes.length > 0 && (
                <>
                    <Heading>What it keeps on this computer</Heading>
                    <ul className="text-xs text-fg-dim">
                        {plan.dataTypes.map((type) => (
                            <li key={type.id}>
                                <span className="text-fg-muted">{type.name}</span>:{' '}
                                {type.description}
                            </li>
                        ))}
                    </ul>
                </>
            )}
            {/* An add-on records into its target's data, which may be synced. */}
            {!plan.addon && (
                <p className="text-xs text-fg-dim">
                    {!plan.webSupport
                        ? 'Its data stays on this computer.'
                        : update
                          ? 'Updating does not turn on web sync or add to what you chose to share.'
                          : 'Its data stays on this computer unless you later turn on web sync for it.'}
                </p>
            )}
            {error && <Notice tone="danger">{error}</Notice>}
        </Modal>
    )
}
