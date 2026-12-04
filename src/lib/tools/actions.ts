import { createContext, useContext } from 'react'

import type { InstalledTool } from '../ipc/schemas'

export type ToolActions = {
    /** The tool being fetched or installed, if any; one at a time. */
    busy: string | null
    /** Install and update are the same thing: fetch, show what it asks, confirm. */
    install: (toolId: string) => void
    /** Debug builds only: pick an unpacked tool folder. */
    loadFolder: () => void
    uninstall: (tool: InstalledTool) => void
}

export const ToolActionsContext = createContext<ToolActions | null>(null)

export function useToolActions(): ToolActions {
    const value = useContext(ToolActionsContext)
    if (!value) throw new Error('useToolActions needs ToolActionsProvider')
    return value
}
