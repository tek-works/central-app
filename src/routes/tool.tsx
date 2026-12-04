import { useParams } from 'react-router'

import { RequireAuth } from '~/components/require-auth'
import { Page } from '~/components/ui'
import { findTool } from '~/tools/registry'
import { NotFound } from './not-found'

export function ToolPage() {
    const tool = findTool(useParams().id)
    if (!tool) return <NotFound />

    const body = (
        <Page title={tool.name}>
            <tool.component />
        </Page>
    )
    return tool.requiresAuth ? <RequireAuth title={tool.name}>{body}</RequireAuth> : body
}
