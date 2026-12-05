/** Installed tools in the sidebar, folded by group and sub-group. */
import { ChevronRight, Plus, Wrench } from 'lucide-react'
import type { ReactNode } from 'react'
import { Link, useMatch } from 'react-router'

import type { InstalledTool } from '~/lib/ipc/schemas'
import { useSettings } from '~/lib/settings/context'
import { categoryPath, groupTools, type ToolSubGroup } from '~/lib/tools/categories'
import { Item, ITEM } from './sidebar-item'

function ToolItem({ tool, collapsed }: { tool: InstalledTool; collapsed: boolean }) {
    return (
        <Item
            to={`/tools/${tool.id}`}
            icon={Wrench}
            image={tool.icon}
            label={tool.name}
            hint={categoryPath(tool.category)}
            dimmed={!tool.enabled}
            update={tool.updateVersion !== null}
            collapsed={collapsed}
        />
    )
}

/** Children hang off a guide line under their heading. */
const Branch = ({ children }: { children: ReactNode }) => (
    <div className="ml-4 flex flex-col gap-0.5 border-l border-border pl-1.5">
        {children}
    </div>
)

function Fold({
    group,
    open,
    current,
    onToggle,
    icon,
    count,
    children,
}: {
    group: ToolSubGroup
    open: boolean
    /** The open page is somewhere inside. */
    current: boolean
    onToggle: () => void
    icon?: ReactNode
    count: number
    children: ReactNode
}) {
    return (
        <>
            <button
                type="button"
                onClick={onToggle}
                aria-expanded={open}
                className={`${ITEM} hover:bg-surface-2/70 hover:text-fg ${
                    icon ? 'font-medium' : 'h-7 text-xs'
                } ${current && !open ? 'text-brand' : icon ? 'text-fg' : 'text-fg-dim'}`}
            >
                {icon}
                <span className="truncate">{group.name}</span>
                {!open && (
                    <span className="ml-auto rounded-full bg-surface-2 px-1.5 text-[0.625rem] text-fg-dim">
                        {count}
                    </span>
                )}
                <ChevronRight
                    aria-hidden
                    className={`size-3.5 shrink-0 text-fg-dim transition-transform ${open ? 'ml-auto rotate-90' : ''}`}
                />
            </button>
            {open && <Branch>{children}</Branch>}
        </>
    )
}

export function SidebarTools({
    tools,
    collapsed,
}: {
    tools: InstalledTool[]
    collapsed: boolean
}) {
    const { settings, patch } = useSettings()
    const activeId = useMatch('/tools/:id')?.params.id
    const closed = settings.sidebarClosedGroups
    const groups = groupTools(tools)

    const toggle = (key: string) =>
        patch({
            sidebarClosedGroups: closed.includes(key)
                ? closed.filter((other) => other !== key)
                : [...closed, key],
        })
    const holds = (list: InstalledTool[]) => list.some((tool) => tool.id === activeId)
    const items = (list: InstalledTool[]) =>
        list.map((tool) => <ToolItem key={tool.id} tool={tool} collapsed={collapsed} />)

    if (tools.length === 0) {
        return (
            <Link
                to="/discover"
                title={collapsed ? 'Add a tool' : undefined}
                aria-label="Add a tool"
                className={`${ITEM} border border-dashed border-border-strong text-fg-dim hover:border-brand hover:text-brand ${collapsed ? 'justify-center px-0' : ''}`}
            >
                <Plus aria-hidden className="size-4 shrink-0" />
                {!collapsed && <span>Add a tool</span>}
            </Link>
        )
    }

    // The narrow rail has no room for headings: icons, a rule between groups.
    if (collapsed) {
        return groups.map((group, index) => (
            <div key={group.key} className="flex flex-col gap-0.5">
                {index > 0 && (
                    <div aria-hidden className="mx-3 my-1 border-t border-border" />
                )}
                {items([...group.tools, ...group.subs.flatMap((sub) => sub.tools)])}
            </div>
        ))
    }

    return groups.map((group) => {
        const all = [...group.tools, ...group.subs.flatMap((sub) => sub.tools)]
        const Icon = group.icon

        return (
            <Fold
                key={group.key}
                group={group}
                open={!closed.includes(group.key)}
                current={holds(all)}
                onToggle={() => toggle(group.key)}
                icon={
                    <Icon
                        aria-hidden
                        className="size-4 shrink-0 text-fg-muted"
                        strokeWidth={1.75}
                    />
                }
                count={all.length}
            >
                {items(group.tools)}
                {group.subs.map((sub) => (
                    <Fold
                        key={sub.key}
                        group={sub}
                        open={!closed.includes(sub.key)}
                        current={holds(sub.tools)}
                        onToggle={() => toggle(sub.key)}
                        count={sub.tools.length}
                    >
                        {items(sub.tools)}
                    </Fold>
                ))}
            </Fold>
        )
    })
}
