export function countDiagnostics(diagnostics) {
    const counts = new Map()

    for (const diagnostic of diagnostics) {
        const key = `${diagnostic.location.path}\t${diagnostic.category}\t${diagnostic.severity}`
        counts.set(key, (counts.get(key) ?? 0) + 1)
    }

    return counts
}

export function findRegressions(current, baseline) {
    return [...current.entries()]
        .filter(([key, count]) => count > (baseline[key] ?? 0))
        .map(([key, count]) => ({ key, count, allowed: baseline[key] ?? 0 }))
}
