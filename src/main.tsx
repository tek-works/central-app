import '@fontsource-variable/inter/wght.css'
import '@fontsource-variable/space-grotesk/wght.css'
import '@fontsource/chakra-petch/latin-600.css'
import '@fontsource/chakra-petch/latin-700.css'
import './styles/app.css'

import { QueryClientProvider } from '@tanstack/react-query'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { HashRouter } from 'react-router'

import { App } from './app'
import { ErrorBoundary } from './components/error-boundary'
import { inTauri } from './lib/ipc'
import { queryClient } from './lib/query'

async function boot() {
    // Plain-browser development only; the branch is removed from production builds.
    if (import.meta.env.DEV && !inTauri()) {
        const { installMock } = await import('./dev/mock')
        installMock()
    }

    const root = document.getElementById('root')
    if (!root) throw new Error('#root is missing')

    createRoot(root).render(
        <StrictMode>
            <QueryClientProvider client={queryClient}>
                <HashRouter>
                    <ErrorBoundary>
                        <App />
                    </ErrorBoundary>
                </HashRouter>
            </QueryClientProvider>
        </StrictMode>
    )
}

void boot()
