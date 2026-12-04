import { useSearchParams } from 'react-router'

import { Page } from '~/components/ui'
import { Articles } from './articles'
import { Catalogue } from './tools'

const TABS = [
    { id: 'tools', label: 'Tools', body: Catalogue },
    { id: 'articles', label: 'Articles', body: Articles },
] as const

export function Discover() {
    const [params, setParams] = useSearchParams()
    const active = TABS.find((tab) => tab.id === params.get('tab')) ?? TABS[0]
    const Body = active.body

    return (
        <Page
            title="Discover"
            tabs={
                <nav aria-label="Discover sections" className="flex gap-1 px-3">
                    {TABS.map((tab) => (
                        <button
                            key={tab.id}
                            type="button"
                            aria-current={tab === active ? 'page' : undefined}
                            onClick={() => setParams({ tab: tab.id }, { replace: true })}
                            className={`h-8 shrink-0 border-b-2 px-2.5 text-xs font-semibold -outline-offset-2 ${
                                tab === active
                                    ? 'border-brand text-brand'
                                    : 'border-transparent text-fg-muted hover:text-fg'
                            }`}
                        >
                            {tab.label}
                        </button>
                    ))}
                </nav>
            }
        >
            <Body />
        </Page>
    )
}
