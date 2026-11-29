import { spawnSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { countDiagnostics, findRegressions } from './biome-lint-baseline.mjs'

const baselinePath = new URL('../biome-lint-baseline.json', import.meta.url)
const packageJson = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'))
const report = spawnSync(
    'bunx',
    ['biome', 'lint', '--reporter=json', '--max-diagnostics=none'],
    { encoding: 'utf8' },
)

if (report.error) {
    throw report.error
}

const jsonStart = report.stdout.indexOf('{')
if (jsonStart < 0) {
    process.stderr.write(report.stderr)
    throw new Error('Biome did not produce a JSON lint report.')
}

const diagnostics = JSON.parse(report.stdout.slice(jsonStart)).diagnostics
const counts = countDiagnostics(diagnostics)

if (process.argv.includes('--write')) {
    const entries = Object.fromEntries([...counts].sort(([left], [right]) => left.localeCompare(right)))
    writeFileSync(
        baselinePath,
        `${JSON.stringify(
            { biomeVersion: packageJson.devDependencies['@biomejs/biome'], diagnostics: entries },
            null,
            4,
        )}\n`,
    )
    process.stdout.write(`Wrote ${counts.size} file/rule/severity baseline entries.\n`)
    process.exitCode = 0
} else {
    let baseline
    try {
        baseline = JSON.parse(readFileSync(baselinePath, 'utf8'))
    } catch (error) {
        throw new Error('Lint baseline is missing or invalid. Regenerate it intentionally with --write.', {
            cause: error,
        })
    }

    if (baseline.biomeVersion !== packageJson.devDependencies['@biomejs/biome']) {
        throw new Error('The Biome version changed. Review and regenerate the lint baseline intentionally.')
    }

    let baselineUpdateFailed = false
    const baseSha = process.env.LUSTRA_BASE_SHA
    if (baseSha) {
        const baseSnapshot = spawnSync('git', ['show', `${baseSha}:biome-lint-baseline.json`], {
            encoding: 'utf8',
        })
        if (baseSnapshot.status === 0) {
            const previous = JSON.parse(baseSnapshot.stdout)
            const increases = findRegressions(new Map(Object.entries(baseline.diagnostics)), previous.diagnostics)
            if (increases.length > 0) {
                process.stderr.write('The committed lint baseline cannot increase:\n')
                for (const increase of increases) {
                    const [file, rule, severity] = increase.key.split('\t')
                    process.stderr.write(
                        `- ${file}: ${rule} (${severity}) ${increase.allowed} -> ${increase.count}\n`,
                    )
                }
                process.exitCode = 1
                baselineUpdateFailed = true
            }
        } else {
            const commit = spawnSync('git', ['cat-file', '-e', baseSha], { encoding: 'utf8' })
            if (commit.status !== 0) {
                throw new Error(`Cannot find the CI base commit ${baseSha}.`)
            }
        }
    }

    const regressions = baselineUpdateFailed ? [] : findRegressions(counts, baseline.diagnostics)

    if (baselineUpdateFailed) {
        // The baseline update failure above already explains the regression.
    } else if (regressions.length > 0) {
        process.stderr.write('Biome lint diagnostics increased above the committed baseline:\n')
        for (const regression of regressions) {
            const [file, rule, severity] = regression.key.split('\t')
            process.stderr.write(
                `- ${file}: ${rule} (${severity}) ${regression.allowed} -> ${regression.count}\n`,
            )
        }
        process.exitCode = 1
    } else {
        process.stdout.write(`Biome lint diagnostics are within the ${counts.size}-entry baseline.\n`)
    }
}
