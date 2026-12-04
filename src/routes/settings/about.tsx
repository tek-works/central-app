import { SiteButton } from '~/components/site-button'
import { CentralLogo, Mark, Wordmark } from '~/components/brand'
import { Notice, Row, Section } from '~/components/ui'
import { useAppInfo } from '~/lib/app-info'
import { messageOf } from '~/lib/ipc'

export function About() {
    const info = useAppInfo()
    const data = info.data

    const facts: [string, string | undefined][] = [
        ['Version', data?.version],
        ['Platform', data && `${data.platform} (${data.arch})`],
        ['Server', data?.apiBase],
        ['Build', data && (data.debug ? 'Debug' : 'Release')],
    ]

    return (
        <>
            {info.error && <Notice tone="danger">{messageOf(info.error)}</Notice>}
            <Section>
                <div className="flex items-center gap-3 p-3">
                    <Mark className="size-10" />
                    <div className="flex flex-col items-start gap-1">
                        <Wordmark className="text-xl leading-none" />
                        <CentralLogo />
                    </div>
                </div>
                {facts.map(([label, value]) => (
                    <Row key={label} label={label}>
                        <span className="selectable text-fg-muted">{value ?? '—'}</span>
                    </Row>
                ))}
            </Section>
            <div className="flex flex-wrap items-center gap-2">
                <SiteButton page="home">Website</SiteButton>
                <SiteButton page="support">Support</SiteButton>
            </div>
        </>
    )
}
