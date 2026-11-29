import { ArrowLeft, Check, RotateCcw } from 'lucide-react'
import { useTranslation } from 'react-i18next'
import type { SessionPhoto } from '../../types/photo'
import type { ExportOutcome } from './export-model'

export type ExportReport = {
    outcomes: Map<string, ExportOutcome | { type: 'cancelled' }>
    cancelled: boolean
    cleanupErrors: string[]
}

type ExportResultProps = {
    photos: SessionPhoto[]
    report: ExportReport
    destination: string
    finishing: boolean
    onBackToEditing: () => void
    onRetry: (photos: SessionPhoto[]) => void
    onExportAgain: () => void
    onFinish: () => void
}

export function ExportResult({
    photos,
    report,
    destination,
    finishing,
    onBackToEditing,
    onRetry,
    onExportAgain,
    onFinish,
}: ExportResultProps) {
    const { t } = useTranslation()
    const failed = photos.filter((photo) => report.outcomes.get(photo.id)?.type === 'failed')
    const saved = [...report.outcomes.values()].filter((result) => result.type === 'success').length
    const stopped = [...report.outcomes.values()].filter(
        (result) => result.type === 'cancelled',
    ).length

    return (
        <div className="export-result">
            <p className="export-summary">
                <span className={saved ? 'export-summary__saved' : undefined}>
                    {saved > 0 && <Check size={17} aria-hidden="true" />}
                    {t('export.savedCount', { count: saved })}
                </span>
                {failed.length > 0 && (
                    <span className="export-summary__failed">
                        {t('export.failedCount', { count: failed.length })}
                    </span>
                )}
                {stopped > 0 && <span>{t('export.skippedCount', { count: stopped })}</span>}
            </p>
            {saved > 0 && (
                <p className="export-result__destination" title={destination}>
                    {destination}
                </p>
            )}
            {!!failed.length && (
                <div className="export-failed">
                    <h2>{t('export.failedTitle')}</h2>
                    <ul>
                        {failed.map((photo) => (
                            <li key={photo.id}>
                                <strong>{photo.name}</strong>
                                <span>{t('export.photoFailed')}</span>
                            </li>
                        ))}
                    </ul>
                </div>
            )}
            {!!report.cleanupErrors.length && (
                <div className="export-error" role="alert">
                    <strong>
                        {report.cleanupErrors.length === 1
                            ? t('export.cleanupFailed')
                            : t('export.cleanupFailedCount', {
                                  count: report.cleanupErrors.length,
                              })}
                    </strong>
                </div>
            )}
            <div className="export-actions export-result__actions">
                <button
                    className="button button--quiet"
                    type="button"
                    onClick={onBackToEditing}
                    disabled={finishing}
                >
                    <ArrowLeft size={15} aria-hidden="true" /> {t('export.backToEditing')}
                </button>
                <div>
                    {failed.length > 0 && (
                        <button
                            className="button button--secondary"
                            type="button"
                            onClick={() => onRetry(failed)}
                            disabled={finishing}
                        >
                            <RotateCcw size={15} aria-hidden="true" /> {t('export.retryFailed')}
                        </button>
                    )}
                    <button
                        className="button button--secondary"
                        type="button"
                        onClick={onExportAgain}
                        disabled={finishing}
                    >
                        {t('export.exportAgain')}
                    </button>
                    <button
                        className="button button--primary"
                        type="button"
                        onClick={onFinish}
                        disabled={finishing}
                    >
                        {t('export.finish')}
                    </button>
                </div>
            </div>
        </div>
    )
}
