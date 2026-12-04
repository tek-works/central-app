import type { PermissionInfo } from '~/lib/ipc/schemas'
import { Badge } from './ui'

export function PermissionList({
    permissions,
    added = [],
}: {
    permissions: readonly PermissionInfo[]
    /** Ids not approved before, marked as new. */
    added?: readonly string[]
}) {
    if (permissions.length === 0) {
        return (
            <p className="rounded-lg border border-border px-3 py-2 text-xs text-fg-dim">
                No permissions. It can only show its own screens and keep its own data.
            </p>
        )
    }
    return (
        <ul className="divide-y divide-border rounded-lg border border-border">
            {permissions.map((permission) => (
                <li key={permission.id} className="px-3 py-2">
                    <span className="flex items-center gap-2 font-medium">
                        {permission.title}
                        {added.includes(permission.id) && (
                            <Badge tone="warning">New</Badge>
                        )}
                    </span>
                    <span className="block text-xs text-fg-dim">
                        {permission.description}
                    </span>
                </li>
            ))}
        </ul>
    )
}
