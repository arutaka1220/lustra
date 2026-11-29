import type { FrameSettings } from '../../types/photo'
import { initialFrame, initialPortraitCardSettings } from '../../store/session-store'

export type ResetCategory = 'canvas' | 'frame' | 'padding' | 'effects'

export type CategoryReset = {
    keys: (keyof FrameSettings)[]
    defaults: Partial<FrameSettings>
}

const standardEffectKeys: (keyof FrameSettings)[] = [
    'blurStrength',
    'backgroundBrightness',
    'backgroundOpacity',
    'ambientIntensity',
    'ambientSoftness',
    'ambientBrightness',
    'ambientColorSource',
    'edgeStretchMode',
    'edgeStretchBlur',
    'edgeStretchFade',
    'showInset',
    'showShadow',
]

const portraitEffectKeys: (keyof FrameSettings)[] = [
    'portraitPhotoSize',
    'portraitVerticalPosition',
    'portraitBackgroundStyle',
    'portraitBackgroundCustomColor',
    'portraitBackgroundBlur',
    'portraitBackgroundBrightness',
]

export function getCategoryReset(category: ResetCategory, frame: FrameSettings): CategoryReset {
    const styleAppearanceKeys =
        frame.style === 'blurred'
            ? standardEffectKeys.slice(0, 3)
            : frame.style === 'ambientGradient'
              ? standardEffectKeys.slice(3, 7)
              : frame.style === 'edgeStretch'
                ? standardEffectKeys.slice(7, 10)
                : []
    const keys: (keyof FrameSettings)[] =
        category === 'canvas'
            ? ['canvasLayout', 'portraitRatio']
            : category === 'frame'
              ? frame.canvasLayout === 'portraitCard'
                  ? [
                        'portraitBackgroundStyle',
                        'portraitBackgroundCustomColor',
                        'autoTextColor',
                        'manualTextColor',
                    ]
                  : ['style', 'customColor', 'autoTextColor', 'manualTextColor']
              : category === 'padding'
                ? [
                      'top',
                      'bottom',
                      'left',
                      'right',
                      'linkSides',
                      'linkVertical',
                      'linkedPaddingRestore',
                  ]
                : frame.canvasLayout === 'portraitCard'
                  ? portraitEffectKeys
                  : [...styleAppearanceKeys, 'showInset', 'showShadow']

    const defaults: Partial<FrameSettings> =
        category === 'canvas'
            ? { canvasLayout: 'standard', portraitRatio: undefined }
            : category === 'frame'
              ? frame.canvasLayout === 'portraitCard'
                  ? {
                        portraitBackgroundStyle:
                            initialPortraitCardSettings.portraitBackgroundStyle,
                        portraitBackgroundCustomColor:
                            initialPortraitCardSettings.portraitBackgroundCustomColor,
                        autoTextColor: true,
                    }
                  : { style: initialFrame.style, customColor: undefined, autoTextColor: true }
              : category === 'padding'
                ? {
                      top: initialFrame.top,
                      bottom: initialFrame.bottom,
                      left: initialFrame.left,
                      right: initialFrame.right,
                      linkSides: initialFrame.linkSides,
                      linkVertical: initialFrame.linkVertical,
                      linkedPaddingRestore: undefined,
                      aspectPadding: undefined,
                  }
                : frame.canvasLayout === 'portraitCard'
                  ? {
                        portraitPhotoSize: initialPortraitCardSettings.portraitPhotoSize,
                        portraitVerticalPosition:
                            initialPortraitCardSettings.portraitVerticalPosition,
                        portraitBackgroundStyle:
                            initialPortraitCardSettings.portraitBackgroundStyle,
                        portraitBackgroundCustomColor:
                            initialPortraitCardSettings.portraitBackgroundCustomColor,
                        portraitBackgroundBlur: initialPortraitCardSettings.portraitBackgroundBlur,
                        portraitBackgroundBrightness:
                            initialPortraitCardSettings.portraitBackgroundBrightness,
                    }
                  : {
                        blurStrength: initialFrame.blurStrength,
                        backgroundBrightness: initialFrame.backgroundBrightness,
                        backgroundOpacity: initialFrame.backgroundOpacity,
                        ambientIntensity: initialFrame.ambientIntensity,
                        ambientSoftness: initialFrame.ambientSoftness,
                        ambientBrightness: initialFrame.ambientBrightness,
                        ambientColorSource: initialFrame.ambientColorSource,
                        edgeStretchMode: initialFrame.edgeStretchMode,
                        edgeStretchBlur: initialFrame.edgeStretchBlur,
                        edgeStretchFade: initialFrame.edgeStretchFade,
                        showInset: initialFrame.showInset,
                        showShadow: initialFrame.showShadow,
                    }

    if (category !== 'effects') return { keys, defaults }

    return {
        keys,
        defaults: Object.fromEntries(
            keys.filter((key) => Object.hasOwn(defaults, key)).map((key) => [key, defaults[key]]),
        ) as Partial<FrameSettings>,
    }
}
