/**
 * Install, update and uninstall, kept above the screens so that moving around
 * while a package downloads does not lose it.
 */
import { useQueryClient } from '@tanstack/react-query'
import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'

import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { InstalledTool, InstallPlan } from '~/lib/ipc/schemas'
import { ToolActionsContext, type ToolActions } from '~/lib/tools/actions'
import { useToolsChanged } from '~/lib/tools/queries'
import { InstallDialog } from './install-dialog'
import { UninstallDialog } from './uninstall-dialog'
import { Button, Notice } from './ui'

export function ToolActionsProvider({ children }: { children: ReactNode }) {
    const client = useQueryClient()
    const changed = useToolsChanged()
    const [busy, setBusy] = useState<string | null>(null)
    const [plan, setPlan] = useState<InstallPlan | null>(null)
    const [removing, setRemoving] = useState<InstalledTool | null>(null)
    const [working, setWorking] = useState(false)
    const [dialogError, setDialogError] = useState<string | null>(null)
    const [failure, setFailure] = useState<string | null>(null)
    /** Set synchronously, so a double click cannot start two. */
    const locked = useRef(false)

    const release = () => {
        locked.current = false
        setBusy(null)
        setPlan(null)
        setWorking(false)
        setDialogError(null)
    }

    const confirm = async (next: InstallPlan) => {
        // Exactly the list that was shown; Rust refuses anything else.
        changed(
            await ipc.toolInstallConfirm(
                next.planId,
                next.permissions.map((permission) => permission.id)
            )
        )
        release()
    }

    const prepare = async (
        label: string,
        fetchPlan: () => Promise<InstallPlan | null>
    ) => {
        if (locked.current) return
        locked.current = true
        setBusy(label)
        setFailure(null)
        try {
            const next = await fetchPlan()
            if (!next) release()
            else if (next.needsApproval) setPlan(next)
            else await confirm(next)
        } catch (err) {
            release()
            setFailure(messageOf(err))
            // The catalogue or the list may be what was out of date.
            void client.invalidateQueries({ queryKey: ['tools'] })
        }
    }

    // The context value stays stable; it reaches the current `prepare` through this.
    const latest = useRef(prepare)
    useLayoutEffect(() => {
        latest.current = prepare
    })

    const value = useMemo<ToolActions>(
        () => ({
            busy,
            install: (toolId) =>
                void latest.current(toolId, () => ipc.toolInstallPrepare(toolId, null)),
            loadFolder: () => void latest.current('', ipc.devToolLoad),
            uninstall: (tool) => {
                setDialogError(null)
                setRemoving(tool)
            },
        }),
        [busy]
    )

    return (
        <ToolActionsContext.Provider value={value}>
            {children}
            {failure && (
                <div className="fixed right-3 bottom-3 z-30 w-96 max-w-[90vw] rounded-lg bg-surface shadow-xl">
                    <Notice
                        tone="danger"
                        action={<Button onClick={() => setFailure(null)}>Dismiss</Button>}
                    >
                        {failure}
                    </Notice>
                </div>
            )}
            {plan && (
                <InstallDialog
                    plan={plan}
                    busy={working}
                    error={dialogError}
                    onCancel={() => {
                        if (working) return
                        void ipc.toolInstallCancel(plan.planId).catch(() => {})
                        release()
                    }}
                    onApprove={() => {
                        setWorking(true)
                        setDialogError(null)
                        confirm(plan).catch((err: unknown) => {
                            setWorking(false)
                            setDialogError(messageOf(err))
                        })
                    }}
                />
            )}
            {removing && (
                <UninstallDialog
                    tool={removing}
                    busy={working}
                    error={dialogError}
                    onCancel={() => {
                        if (!working) setRemoving(null)
                    }}
                    onConfirm={(choice) => {
                        setWorking(true)
                        setDialogError(null)
                        ipc.toolUninstall({ toolId: removing.id, ...choice })
                            .then((installed) => {
                                changed(installed)
                                setRemoving(null)
                            })
                            .catch((err: unknown) => setDialogError(messageOf(err)))
                            .finally(() => setWorking(false))
                    }}
                />
            )}
        </ToolActionsContext.Provider>
    )
}
