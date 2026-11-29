import { describe, expect, it } from 'vitest'
import { countDiagnostics, findRegressions } from '../scripts/biome-lint-baseline.mjs'

describe('Biome lint baseline', () => {
    it('counts diagnostics separately by file, rule, and severity', () => {
        const counts = countDiagnostics([
            {
                location: { path: 'src/App.tsx' },
                category: 'lint/a11y/noButtonType',
                severity: 'error',
            },
            {
                location: { path: 'src/App.tsx' },
                category: 'lint/a11y/noButtonType',
                severity: 'error',
            },
            {
                location: { path: 'src/App.tsx' },
                category: 'lint/a11y/noLabelWithoutControl',
                severity: 'error',
            },
            {
                location: { path: 'src/App.tsx' },
                category: 'lint/style/noNonNullAssertion',
                severity: 'warning',
            },
        ])

        expect(counts.get('src/App.tsx\tlint/a11y/noButtonType\terror')).toBe(2)
        expect(counts.get('src/App.tsx\tlint/a11y/noLabelWithoutControl\terror')).toBe(1)
        expect(counts.get('src/App.tsx\tlint/style/noNonNullAssertion\twarning')).toBe(1)
    })

    it('accepts unchanged or reduced diagnostic counts', () => {
        const current = new Map([
            ['src/App.tsx\tlint/a11y/noButtonType\terror', 3],
            ['src/Editor.tsx\tlint/style/noNonNullAssertion\twarning', 1],
        ])
        const baseline = {
            'src/App.tsx\tlint/a11y/noButtonType\terror': 3,
            'src/Editor.tsx\tlint/style/noNonNullAssertion\twarning': 2,
        }

        expect(findRegressions(current, baseline)).toEqual([])
    })

    it('reports increases and newly introduced file-rule pairs', () => {
        const current = new Map([
            ['src/App.tsx\tlint/a11y/noButtonType\terror', 4],
            ['src/NewScreen.tsx\tlint/a11y/noLabelWithoutControl\terror', 1],
        ])
        const baseline = { 'src/App.tsx\tlint/a11y/noButtonType\terror': 3 }

        expect(findRegressions(current, baseline)).toEqual([
            { key: 'src/App.tsx\tlint/a11y/noButtonType\terror', count: 4, allowed: 3 },
            {
                key: 'src/NewScreen.tsx\tlint/a11y/noLabelWithoutControl\terror',
                count: 1,
                allowed: 0,
            },
        ])
    })
})
