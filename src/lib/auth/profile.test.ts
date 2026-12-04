import { describe, expect, it } from 'vitest'

import { profileState } from './profile'

describe('profile recovery', () => {
    it('has nothing to do when signed out or when the user is known', () => {
        expect(profileState(false, false, 3)).toBe('ready')
        expect(profileState(true, true, 3)).toBe('ready')
    })

    it('loads once, then says it is unavailable until a user arrives', () => {
        expect(profileState(true, false, 0)).toBe('loading')
        expect(profileState(true, false, 1)).toBe('unavailable')
        expect(profileState(true, true, 1)).toBe('ready')
    })
})
