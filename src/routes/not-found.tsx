import { Compass } from 'lucide-react'
import { Link } from 'react-router'

import { EmptyState, Page } from '~/components/ui'

export function NotFound() {
    return (
        <Page title="Not found">
            <EmptyState
                icon={Compass}
                title="Nothing here"
                action={
                    <Link
                        to="/"
                        className="text-xs font-semibold text-brand hover:underline"
                    >
                        Back to Home
                    </Link>
                }
            />
        </Page>
    )
}
