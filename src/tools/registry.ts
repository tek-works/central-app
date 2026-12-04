/**
 * The TekWorks tools. Adding one is one entry here: it appears in the sidebar
 * and on Home, and is served at /tools/<id>.
 *
 * What a tool stores, may sync and alerts on is declared on the Rust side
 * (`tekworks_core::data::Hub::register`, see docs/contract.md) under the same id.
 */
import type { LucideIcon } from 'lucide-react'
import type { ComponentType } from 'react'

export type Tool = {
    /** URL segment: lowercase letters, digits and dashes. */
    id: string
    name: string
    description: string
    icon: LucideIcon
    component: ComponentType
    requiresAuth?: boolean
}

export const tools: readonly Tool[] = []

export const findTool = (id: string | undefined) => tools.find((tool) => tool.id === id)
