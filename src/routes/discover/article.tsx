import { ArrowLeft, ExternalLink } from 'lucide-react'
import { useState } from 'react'
import { Link, useParams } from 'react-router'

import { LoadFailure } from '~/components/load-failure'
import { Markdown } from '~/components/markdown'
import { Button, Loading, Notice, Page } from '~/components/ui'
import { formatDate } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import { useArticle } from '~/lib/tools/queries'

export function ArticlePage() {
    const slug = useParams().slug ?? ''
    const query = useArticle(slug)
    const [failed, setFailed] = useState<string | null>(null)
    const article = query.data

    return (
        <Page
            title="Discover"
            actions={
                <>
                    <Link
                        to="/discover?tab=articles"
                        className="inline-flex items-center gap-1 text-xs font-semibold text-fg-muted hover:text-fg"
                    >
                        <ArrowLeft aria-hidden className="size-3.5" />
                        All articles
                    </Link>
                    {article?.canOpen && (
                        <Button
                            icon={ExternalLink}
                            onClick={() => {
                                setFailed(null)
                                ipc.discoverOpenArticle(article.slug).catch(
                                    (err: unknown) => setFailed(messageOf(err))
                                )
                            }}
                        >
                            Open on website
                        </Button>
                    )}
                </>
            }
        >
            {failed && <Notice tone="danger">{failed}</Notice>}
            {article ? (
                <article className="flex max-w-2xl flex-col gap-3">
                    <header>
                        <h2 className="selectable text-lg">{article.title}</h2>
                        <p className="text-xs text-fg-dim">
                            {article.author} · {formatDate(article.publishedAt)}
                        </p>
                    </header>
                    {article.imageUrl?.startsWith('https://') && (
                        <img
                            src={article.imageUrl}
                            alt=""
                            referrerPolicy="no-referrer"
                            className="max-h-64 w-full rounded-lg object-cover"
                        />
                    )}
                    <Markdown>{article.body}</Markdown>
                </article>
            ) : query.isError ? (
                <LoadFailure error={query.error} onRetry={() => void query.refetch()} />
            ) : (
                <Loading />
            )}
        </Page>
    )
}
