import { fitCropRatio, INITIAL_CROP_TRANSFORM, ratioValue } from '../features/editor/crop-model'
import { changedValues } from './session-history'
import type { PhotoEdit, ValueChange } from './session-history'
import type { SessionPhoto } from '../types/photo'

export type PhotoCropChanges = {
    photos: SessionPhoto[]
    values: Record<string, ValueChange<PhotoEdit>>
}

export function normalizeCropTransform(
    crop: SessionPhoto['cropTransform'],
): SessionPhoto['cropTransform'] {
    if (!crop) return undefined
    const isInitial =
        crop.x === INITIAL_CROP_TRANSFORM.x &&
        crop.y === INITIAL_CROP_TRANSFORM.y &&
        crop.width === INITIAL_CROP_TRANSFORM.width &&
        crop.height === INITIAL_CROP_TRANSFORM.height &&
        (crop.rotation ?? INITIAL_CROP_TRANSFORM.rotation) === INITIAL_CROP_TRANSFORM.rotation &&
        (crop.ratio ?? INITIAL_CROP_TRANSFORM.ratio) === INITIAL_CROP_TRANSFORM.ratio &&
        (crop.locked ?? INITIAL_CROP_TRANSFORM.locked) === INITIAL_CROP_TRANSFORM.locked &&
        crop.customRatio === undefined
    return isInitial ? undefined : crop
}

export function photoEditValues(photo: SessionPhoto): PhotoEdit {
    const { overrides, completed, metadataOverrides, source, cropTransform } = photo
    return { overrides, completed, metadataOverrides, source, cropTransform }
}

export function cropPhotosTogether(
    photos: SessionPhoto[],
    activePhotoId: string,
    requestedCrop: SessionPhoto['cropTransform'],
): PhotoCropChanges {
    const cropTransform = normalizeCropTransform(requestedCrop)
    const activePhoto = photos.find((photo) => photo.id === activePhotoId)
    const activeWidth = activePhoto?.imageWidth ?? 0
    const activeHeight = activePhoto?.imageHeight ?? 0
    const activeRatio =
        cropTransform && activeWidth > 0 && activeHeight > 0
            ? cropTransform.ratio === 'free'
                ? (cropTransform.width * activeWidth) / (cropTransform.height * activeHeight)
                : ratioValue(
                      cropTransform.ratio ?? 'original',
                      activeWidth,
                      activeHeight,
                      cropTransform.customRatio,
                  )
            : undefined

    const nextPhotos = [...photos]
    const values: PhotoCropChanges['values'] = {}
    for (let index = 0; index < nextPhotos.length; index += 1) {
        const before = nextPhotos[index]
        const width = before.imageWidth ?? 0
        const height = before.imageHeight ?? 0
        const ratio =
            cropTransform?.locked === false
                ? undefined
                : cropTransform?.ratio === 'free'
                  ? activeRatio
                  : cropTransform && width > 0 && height > 0
                    ? ratioValue(
                          cropTransform.ratio ?? 'original',
                          width,
                          height,
                          cropTransform.customRatio,
                      )
                    : undefined
        const fittedCrop =
            cropTransform && ratio && width > 0 && height > 0
                ? fitCropRatio(cropTransform, width, height, ratio)
                : cropTransform
        const after = {
            ...before,
            cropTransform: fittedCrop
                ? { ...fittedCrop, rotation: fittedCrop.rotation ?? 0 }
                : undefined,
        }
        const change = changedValues(photoEditValues(before), photoEditValues(after))
        if (!change.keys.length) continue
        values[before.id] = change
        nextPhotos[index] = after
    }

    return { photos: nextPhotos, values }
}

export function cropPhotosIndividually(
    photos: SessionPhoto[],
    requestedCrops: Record<string, SessionPhoto['cropTransform']>,
): PhotoCropChanges {
    const cropTransforms = Object.fromEntries(
        Object.entries(requestedCrops).map(([id, crop]) => [id, normalizeCropTransform(crop)]),
    )
    const nextPhotos = [...photos]
    const values: PhotoCropChanges['values'] = {}

    for (let index = 0; index < nextPhotos.length; index += 1) {
        const before = nextPhotos[index]
        if (!Object.hasOwn(cropTransforms, before.id)) continue
        const after = { ...before, cropTransform: cropTransforms[before.id] }
        const change = changedValues(photoEditValues(before), photoEditValues(after))
        if (!change.keys.length) continue
        values[before.id] = change
        nextPhotos[index] = after
    }

    return { photos: nextPhotos, values }
}
