import { describe, expect, it } from 'vitest'
import { initialFrame, initialPortraitCardSettings } from '../src/store/session-store'
import { getCategoryReset } from '../src/features/editor/editor-reset'

describe('editor category resets', () => {
    it('resets canvas layout and ratio without touching frame settings', () => {
        expect(getCategoryReset('canvas', initialFrame)).toEqual({
            keys: ['canvasLayout', 'portraitRatio'],
            defaults: { canvasLayout: 'standard', portraitRatio: undefined },
        })
    })

    it('resets standard frame appearance and text color defaults', () => {
        expect(getCategoryReset('frame', initialFrame)).toEqual({
            keys: ['style', 'customColor', 'autoTextColor', 'manualTextColor'],
            defaults: { style: initialFrame.style, customColor: undefined, autoTextColor: true },
        })
    })

    it('clears linked padding restore data and aspect-specific overrides', () => {
        const reset = getCategoryReset('padding', initialFrame)
        expect(reset.keys).toEqual([
            'top',
            'bottom',
            'left',
            'right',
            'linkSides',
            'linkVertical',
            'linkedPaddingRestore',
        ])
        expect(reset.defaults).toMatchObject({
            top: initialFrame.top,
            bottom: initialFrame.bottom,
            linkSides: initialFrame.linkSides,
            linkVertical: initialFrame.linkVertical,
            linkedPaddingRestore: undefined,
            aspectPadding: undefined,
        })
    })

    it.each([
        ['blurred', ['blurStrength', 'backgroundBrightness', 'backgroundOpacity']],
        [
            'ambientGradient',
            ['ambientIntensity', 'ambientSoftness', 'ambientBrightness', 'ambientColorSource'],
        ],
        ['edgeStretch', ['edgeStretchMode', 'edgeStretchBlur', 'edgeStretchFade']],
        ['black', []],
    ] as const)('targets only %s appearance effects', (style, expectedKeys) => {
        const frame = { ...initialFrame, style }
        expect(getCategoryReset('effects', frame).keys).toEqual([
            ...expectedKeys,
            'showInset',
            'showShadow',
        ])
    })

    it('uses Portrait Card defaults for frame and effects reset groups', () => {
        const frame = { ...initialFrame, ...initialPortraitCardSettings }
        expect(getCategoryReset('frame', frame)).toMatchObject({
            keys: [
                'portraitBackgroundStyle',
                'portraitBackgroundCustomColor',
                'autoTextColor',
                'manualTextColor',
            ],
            defaults: {
                portraitBackgroundStyle: initialPortraitCardSettings.portraitBackgroundStyle,
                portraitBackgroundCustomColor:
                    initialPortraitCardSettings.portraitBackgroundCustomColor,
                autoTextColor: true,
            },
        })
        expect(getCategoryReset('effects', frame)).toEqual({
            keys: [
                'portraitPhotoSize',
                'portraitVerticalPosition',
                'portraitBackgroundStyle',
                'portraitBackgroundCustomColor',
                'portraitBackgroundBlur',
                'portraitBackgroundBrightness',
            ],
            defaults: {
                portraitPhotoSize: initialPortraitCardSettings.portraitPhotoSize,
                portraitVerticalPosition: initialPortraitCardSettings.portraitVerticalPosition,
                portraitBackgroundStyle: initialPortraitCardSettings.portraitBackgroundStyle,
                portraitBackgroundCustomColor:
                    initialPortraitCardSettings.portraitBackgroundCustomColor,
                portraitBackgroundBlur: initialPortraitCardSettings.portraitBackgroundBlur,
                portraitBackgroundBrightness:
                    initialPortraitCardSettings.portraitBackgroundBrightness,
            },
        })
    })
})
