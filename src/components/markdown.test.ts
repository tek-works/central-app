import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'

import { Markdown } from './markdown'

const render = (source: string) =>
    renderToStaticMarkup(createElement(Markdown, null, source))

describe('markdown', () => {
    it('drops raw HTML', () => {
        const html = render(
            'a <script>alert(1)</script> b\n\n<iframe src="https://example.com"></iframe>\n\n<img src=x onerror=alert(1)>\n\n<a href="https://example.com">x</a>'
        )
        expect(html).not.toMatch(/<script|<iframe|<img|<a[ >]|onerror/)
    })

    it('renders no link anyone can follow', () => {
        const html = render(
            '[a](https://example.com) <https://example.com/b> www.example.com [c](javascript:alert(1)) [d](#/account) foot[^1]\n\n[^1]: note'
        )
        expect(html).not.toMatch(/<a[ >]| href=/)
        expect(html).not.toContain('javascript:')
    })

    it('shows only https images', () => {
        expect(render('![ok](https://example.com/a.png)')).toContain('<img')
        for (const src of ['http://example.com/a.png', '/icon.png', 'data:image/png,x']) {
            expect(render(`![alt](${src})`)).not.toContain('<img')
        }
    })
})
