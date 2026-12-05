/** Install, update, open and uninstall for one tool, wherever it is listed. */
import { ArrowUpCircle, Download, LogIn, Settings, Trash2 } from 'lucide-react'
import { useNavigate } from 'react-router'

import { useAuth } from '~/lib/auth/context'
import type { CatalogueTool, InstalledTool } from '~/lib/ipc/schemas'
import { useToolActions } from '~/lib/tools/actions'
import { installBlock } from '~/lib/tools/describe'
import { Button } from './ui'

export function ToolButtons({
    catalogue,
    installed,
    withUninstall,
}: {
    catalogue?: CatalogueTool
    installed?: InstalledTool
    withUninstall?: boolean
}) {
    const navigate = useNavigate()
    const { signedIn, start, ready } = useAuth()
    const actions = useToolActions()
    const id = installed?.id ?? catalogue?.id
    if (!id) return null

    const blocked = catalogue ? installBlock(catalogue, signedIn) : null
    const working = actions.busy === id
    const update = installed
        ? (installed.updateVersion ??
          (catalogue?.updateAvailable ? catalogue.latest.version : null))
        : null

    // What blocks the catalogue's latest does not block another version.
    const updateBlocked = update === catalogue?.latest.version ? blocked : null

    return (
        <div className="flex flex-wrap items-center justify-end gap-2">
            {installed ? (
                <>
                    {update && (
                        <Button
                            variant="primary"
                            icon={ArrowUpCircle}
                            busy={working}
                            disabled={!!actions.busy || !!updateBlocked}
                            title={updateBlocked ?? `Update to ${update}`}
                            onClick={() => actions.install(id)}
                        >
                            Update
                        </Button>
                    )}
                    {installed.addonFor === null && installed.enabled && (
                        <Button onClick={() => void navigate(`/tools/${id}`)}>
                            Open
                        </Button>
                    )}
                    {withUninstall && (
                        <Button
                            variant="ghost"
                            icon={Settings}
                            aria-label="Tool settings"
                            title="Tool settings"
                            onClick={() => void navigate(`/tools/${id}/settings`)}
                        />
                    )}
                    {withUninstall && (
                        <Button
                            variant="ghost"
                            icon={Trash2}
                            disabled={!!actions.busy}
                            onClick={() => actions.uninstall(installed)}
                        >
                            Uninstall
                        </Button>
                    )}
                </>
            ) : catalogue &&
              !signedIn &&
              !catalogue.canDownload &&
              catalogue.access === 'premium' ? (
                <Button icon={LogIn} disabled={!ready} onClick={start}>
                    Sign in
                </Button>
            ) : (
                <Button
                    variant="primary"
                    icon={Download}
                    busy={working}
                    disabled={!!actions.busy || !!blocked}
                    title={blocked ?? undefined}
                    onClick={() => actions.install(id)}
                >
                    Install
                </Button>
            )}
        </div>
    )
}
