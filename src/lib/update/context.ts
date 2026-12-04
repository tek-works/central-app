import { createContext, useContext, useSyncExternalStore } from 'react'

import type { UpdateController } from './controller'

export const UpdateContext = createContext<UpdateController | null>(null)

export function useUpdates() {
    const controller = useContext(UpdateContext)
    if (!controller) throw new Error('useUpdates needs UpdateProvider')
    const state = useSyncExternalStore(controller.subscribe, controller.getState)
    return {
        ...state,
        check: () => void controller.check(),
        install: () => void controller.install(),
        dismiss: controller.dismiss,
    }
}
