import { Gem } from 'lucide-react'

import { Badge } from './ui'

export const PremiumBadge = () => (
    <Badge tone="brand">
        <Gem aria-hidden className="size-2.5" />
        Premium
    </Badge>
)
