import { useEffect, useRef, useState, type ReactNode } from 'react'

import { messageOf } from '../ipc'
import { events, ipc } from '../ipc/commands'
import { useSettings } from '../settings/context'
import { UpdateContext } from './context'
import { createUpdateController, scheduleChecks } from './controller'

export function UpdateProvider({ children }: { children: ReactNode }) {
    const { settings } = useSettings()
    const { autoCheckUpdates, autoInstallUpdates, updateChannel } = settings

    const [controller] = useState(() =>
        createUpdateController({
            check: ipc.updateCheck,
            install: ipc.updateInstall,
            dismiss: ipc.updateDismiss,
            describe: messageOf,
        })
    )

    useEffect(() => events.updateProgress(controller.progress), [controller])
    useEffect(() => events.updateAuto(controller.auto), [controller])

    // A result from another channel no longer applies. Runs before the scheduler.
    const channel = useRef(updateChannel)
    useEffect(() => {
        if (channel.current === updateChannel) return
        channel.current = updateChannel
        controller.reset()
    }, [updateChannel, controller])

    useEffect(() => {
        if (autoCheckUpdates) return scheduleChecks(controller)
    }, [autoCheckUpdates, updateChannel, controller])

    // Turning automatic installs on or off changes what a check answers.
    const auto = useRef(autoInstallUpdates)
    useEffect(() => {
        if (auto.current === autoInstallUpdates) return
        auto.current = autoInstallUpdates
        if (controller.getState().status) void controller.check()
    }, [autoInstallUpdates, controller])

    return <UpdateContext.Provider value={controller}>{children}</UpdateContext.Provider>
}
