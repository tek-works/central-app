import { TriangleAlert } from 'lucide-react'
import { Component, type ErrorInfo, type ReactNode } from 'react'

import { Button, EmptyState } from './ui'

type Props = {
    children: ReactNode
    /** A change of this (the route) tries again. */
    resetKey?: string
    /** Shown instead of the default, for places too small for it. */
    fallback?: ReactNode
}

type State = { failed: boolean; resetKey: string | undefined }

/** What a part of the screen that threw is replaced by, so the rest stays. */
export class ErrorBoundary extends Component<Props, State> {
    state: State = { failed: false, resetKey: this.props.resetKey }

    static getDerivedStateFromError(): Partial<State> {
        return { failed: true }
    }

    static getDerivedStateFromProps(props: Props, state: State): State | null {
        return props.resetKey === state.resetKey
            ? null
            : { failed: false, resetKey: props.resetKey }
    }

    componentDidCatch(error: Error, info: ErrorInfo) {
        console.error(error, info.componentStack)
    }

    render() {
        if (!this.state.failed) return this.props.children
        return (
            this.props.fallback ?? (
                <div role="alert" className="p-4">
                    <EmptyState
                        icon={TriangleAlert}
                        title="This could not be shown"
                        action={
                            <Button onClick={() => this.setState({ failed: false })}>
                                Try again
                            </Button>
                        }
                    >
                        Something went wrong in the app. Your data is not affected.
                    </EmptyState>
                </div>
            )
        )
    }
}
