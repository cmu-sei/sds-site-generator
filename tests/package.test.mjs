import assert from 'node:assert/strict'
import { delimiter, join, resolve } from 'node:path'
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs'
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { fileURLToPath } from 'node:url'
import { parse as parseYaml } from 'yaml'
import test from 'node:test'
import { archiveNames, executablePath, nativeArchiveName, platforms, portableArchiveNames, portableFiles, selectPlatform } from '../scripts/platforms.mjs'
import { archives, buildPages, metadata, releaseIdentity, root, run, runCargo, smokePortable, verifyBundle } from '../scripts/package.mjs'

const tmpdir = () => root

function rustFixture() {
  const temporary = mkdtempSync(join(tmpdir(), 'site-generator-rust-'))
  const env = { ...process.env, PATH: join(temporary, 'empty'), CARGO_HOME: join(temporary, 'cargo home'), RUSTUP_HOME: join(temporary, 'rustup home') }
  delete env.RUSTUP_TOOLCHAIN
  for (const key of Object.keys(env)) {
    if (key !== 'PATH' && key.toLowerCase() === 'path') delete env[key]
  }
  const install = bin => {
    mkdirSync(bin, { recursive: true })
    for (const name of ['cargo', 'rustc']) {
      const executable = join(bin, `${name}${process.platform === 'win32' ? '.exe' : ''}`)
      if (process.platform === 'win32') cpSync(process.execPath, executable)
      else symlinkSync(process.execPath, executable)
    }
  }
  return { temporary, env, install }
}

const rustProbe = ['-e', `
  const { execFileSync } = require('node:child_process');
  const path = Object.entries(process.env).find(([key]) => key.toLowerCase() === 'path')[1];
  process.stdout.write(JSON.stringify({ path, rustc: execFileSync('rustc', ['--version'], { encoding: 'utf8' }).trim() }));
`]

test('developer builds find Cargo and rustc in CARGO_HOME without changing the parent PATH', () => {
  const { temporary, env, install } = rustFixture()
  try {
    const bin = join(env.CARGO_HOME, 'bin')
    install(bin)
    const originalPath = env.PATH
    const result = JSON.parse(runCargo(rustProbe, { env, encoding: 'utf8', stdio: 'pipe' }))
    assert.equal(result.path.split(delimiter)[0], bin)
    assert.equal(result.rustc, process.version)
    assert.equal(env.PATH, originalPath)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('developer builds find a standalone stable toolchain when Rust proxies are absent', () => {
  const { temporary, env, install } = rustFixture()
  try {
    const bin = join(env.RUSTUP_HOME, 'toolchains', 'stable-test-host', 'bin')
    install(bin)
    const result = JSON.parse(runCargo(rustProbe, { env, encoding: 'utf8', stdio: 'pipe' }))
    assert.equal(result.path.split(delimiter)[0], bin)
    assert.equal(result.rustc, process.version)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('standalone Unix toolchains can load LLVM-style shared libraries in build subprocesses', { skip: !['darwin', 'linux'].includes(process.platform) }, () => {
  const { temporary, env, install } = rustFixture()
  try {
    const toolchain = join(env.RUSTUP_HOME, 'toolchains', 'stable-test-host')
    install(join(toolchain, 'bin'))
    const library = join(toolchain, 'lib')
    const tools = join(library, 'rustlib', 'test-host', 'bin')
    mkdirSync(tools, { recursive: true })
    const source = join(temporary, 'probe.c')
    const main = join(temporary, 'main.c')
    const probe = join(tools, 'strip-probe')
    writeFileSync(source, 'int probe(void) { return 0; }\n')
    writeFileSync(main, 'int probe(void); int main(void) { return probe(); }\n')
    const mac = process.platform === 'darwin'
    const libraryFile = mac ? 'libstrip-probe.dylib' : 'libstrip-probe.so'
    const libraryFlags = mac ? ['-dynamiclib', '-Wl,-install_name,@rpath/libstrip-probe.dylib'] : ['-shared', '-fPIC', '-Wl,-soname,libstrip-probe.so']
    const rpath = mac ? '@loader_path/../lib' : '$ORIGIN/../lib'
    run('/usr/bin/cc', [...libraryFlags, source, '-o', join(library, libraryFile)], { stdio: 'pipe' })
    run('/usr/bin/cc', [main, '-L', library, '-lstrip-probe', `-Wl,-rpath,${rpath}`, '-o', probe], { stdio: 'pipe' })
    const libraryKey = mac ? 'DYLD_FALLBACK_LIBRARY_PATH' : 'LD_LIBRARY_PATH'
    env[libraryKey] = join(temporary, 'existing libraries')
    const originalPath = env[libraryKey]
    const result = runCargo(['-e', `
      require('node:child_process').execFileSync(${JSON.stringify(probe)});
      process.stdout.write('stripping succeeded');
    `], { env, encoding: 'utf8', stdio: 'pipe' })
    assert.equal(result, 'stripping succeeded')
    assert.equal(env[libraryKey], originalPath)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('developer builds preserve explicit and default rustup toolchain selections', () => {
  const { temporary, env, install } = rustFixture()
  try {
    install(join(env.RUSTUP_HOME, 'toolchains', 'stable-test-host', 'bin'))
    const selected = 'nightly-test-host'
    const bin = join(env.RUSTUP_HOME, 'toolchains', selected, 'bin')
    install(bin)
    writeFileSync(join(env.RUSTUP_HOME, 'settings.toml'), `default_toolchain = "${selected}"\n`)
    for (const [selection, expected] of [
      [{}, selected],
      [{ RUSTUP_TOOLCHAIN: selected }, selected],
      [{ RUSTUP_TOOLCHAIN: 'stable-test-host' }, 'stable-test-host'],
      [{ RUSTUP_TOOLCHAIN: 'stable' }, 'stable-test-host'],
    ]) {
      const result = JSON.parse(runCargo(rustProbe, { env: { ...env, ...selection }, encoding: 'utf8', stdio: 'pipe' }))
      assert.equal(result.path.split(delimiter)[0], join(env.RUSTUP_HOME, 'toolchains', expected, 'bin'))
    }
    env.RUSTUP_TOOLCHAIN = 'missing-toolchain'
    assert.throws(() => runCargo(rustProbe, { env, stdio: 'pipe' }), /missing-toolchain/)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('developer builds prefer Cargo on PATH and preserve build failures', () => {
  const { temporary, env, install } = rustFixture()
  try {
    env.PATH = join(temporary, 'existing bin')
    install(env.PATH)
    install(join(env.CARGO_HOME, 'bin'))
    const result = JSON.parse(runCargo(rustProbe, { env, encoding: 'utf8', stdio: 'pipe' }))
    assert.equal(result.path, env.PATH)
    assert.throws(() => runCargo(['-e', 'process.exit(7)'], { env, stdio: 'pipe' }), error => error.status === 7)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('developer builds report missing or ambiguous Rust installations explicitly', () => {
  const { temporary, env, install } = rustFixture()
  try {
    assert.throws(() => runCargo(rustProbe, { env, stdio: 'pipe' }), /Install it from https:\/\/rustup\.rs/)
    for (const name of ['stable-first-host', 'stable-second-host']) install(join(env.RUSTUP_HOME, 'toolchains', name, 'bin'))
    assert.throws(() => runCargo(rustProbe, { env, stdio: 'pipe' }), /Multiple stable Rust toolchains/)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('generator test command discovers Cargo and forwards test arguments', { skip: !['darwin', 'linux'].includes(process.platform) }, () => {
  const { temporary, env } = rustFixture()
  try {
    const bin = join(env.CARGO_HOME, 'bin')
    mkdirSync(bin, { recursive: true })
    const source = join(temporary, 'cargo.c')
    writeFileSync(source, '#include <stdio.h>\nint main(int argc, char **argv) { for (int i = 1; i < argc; i++) puts(argv[i]); return 0; }\n')
    run('/usr/bin/cc', [source, '-o', join(bin, 'cargo')], { stdio: 'pipe' })
    const output = run(process.execPath, [join(root, 'scripts/package.mjs'), 'test', '--help'], { env, encoding: 'utf8', stdio: 'pipe' })
    assert.deepEqual(output.trim().split('\n'), ['test', '--all-targets', '--locked', '--help'])
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('npm launcher selects the native binary for all supported platforms', () => {
  assert.equal(platforms.length, 6)
  assert.equal(new Set(platforms.map(selected => `${selected.platform}-${selected.arch}`)).size, 6)
  for (const platform of ['darwin', 'linux', 'win32']) {
    for (const arch of ['x64', 'arm64']) {
      const selected = selectPlatform(platform, arch)
      assert.equal(executablePath('package', selected), join('package', 'native', `${platform}-${arch}`, platform === 'win32' ? 'sds-site-generator.exe' : 'sds-site-generator'))
    }
  }
})

test('unsupported platforms fail explicitly rather than running the wrong binary', () => {
  assert.throws(() => selectPlatform('freebsd', 'x64'), /Unsupported platform/)
  assert.throws(() => selectPlatform('linux', 'ia32'), /Unsupported platform/)
})

test('release identity checks version, tag, scope, and prerelease channel', () => {
  const manifest = metadata()
  const owner = manifest.name.split('/')[0].slice(1)
  assert.deepEqual(releaseIdentity(`v${manifest.version}`, owner), { version: manifest.version, distTag: manifest.version.includes('-beta.') ? 'beta' : 'latest' })
  assert.throws(() => releaseIdentity('v9.9.9', owner), /tag must match/)
  assert.throws(() => releaseIdentity(`v${manifest.version}`, 'another-owner'), /scope must match/)
  const temporary = mkdtempSync(join(tmpdir(), 'site-generator-metadata-'))
  try {
    writeFileSync(join(temporary, 'package.json'), JSON.stringify({ ...manifest, version: '0.2.0-beta.1' }))
    writeFileSync(join(temporary, 'Cargo.toml'), '[package]\nversion = "0.2.0-beta.1"\n')
    assert.equal(releaseIdentity('v0.2.0-beta.1', owner, temporary).distTag, 'beta')
    writeFileSync(join(temporary, 'Cargo.toml'), '[package]\nversion = "0.1.0"\n')
    assert.throws(() => metadata(temporary), /same valid release version/)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('packing fails closed when release binaries are missing', () => {
  const temporary = mkdtempSync(join(tmpdir(), 'site-generator-incomplete-'))
  try {
    for (const file of ['package.json', 'Cargo.toml']) cpSync(join(root, file), join(temporary, file))
    assert.throws(() => verifyBundle(temporary), /Missing release binary/)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

function portableArchiveFixture(hostBinary) {
  const directory = mkdtempSync(join(root, '.portable-package-test-'))
  try {
    for (const file of ['package.json', 'Cargo.toml', 'README.md', 'LICENSE', 'scripts/cli.mjs', 'scripts/platforms.mjs', 'portable', 'vendor/sds-lite/LICENSE', 'vendor/lucide-LICENSE', 'assets/highlight-LICENSE.txt']) {
      mkdirSync(join(directory, file, '..'), { recursive: true })
      cpSync(join(root, file), join(directory, file), { recursive: true })
    }
    for (const selected of platforms) {
      const binary = executablePath(directory, selected)
      mkdirSync(join(binary, '..'), { recursive: true })
      if (hostBinary) {
        cpSync(hostBinary, binary)
        chmodSync(binary, 0o755)
      } else writeFileSync(binary, `fixture ${selected.platform}/${selected.arch}\n`, { mode: 0o755 })
    }
    const manifest = metadata(directory)
    const npm = `${manifest.name.slice(1).replace('/', '-')}-${manifest.version}.tgz`
    writeFileSync(join(directory, npm), 'npm fixture')
    archives(directory)
    return directory
  } catch (error) {
    rmSync(directory, { recursive: true, force: true })
    throw error
  }
}

test('portable archives contain exactly the standalone bundle, hashes, versions, and executable modes', { skip: process.platform === 'win32' }, () => {
  const directory = portableArchiveFixture()
  try {
    const manifest = metadata(directory)
    const output = join(directory, 'release-artifacts')
    const names = archiveNames(manifest.version, manifest.name)
    assert.deepEqual(portableArchiveNames(manifest.version), [
      `sds-site-generator-portable-v${manifest.version}.tar.gz`,
      `sds-site-generator-portable-v${manifest.version}.zip`,
    ])
    assert.equal(names.length, 9)
    assert.deepEqual(readdirSync(output).sort(), [...names, 'SHA256SUMS'].sort())
    assert.equal(readFileSync(join(output, 'SHA256SUMS'), 'utf8'), names.map(name =>
      `${createHash('sha256').update(readFileSync(join(output, name))).digest('hex')}  ${name}\n`).join(''))
    for (const name of portableArchiveNames(manifest.version)) {
      const extracted = join(directory, `extracted ${name}`)
      mkdirSync(extracted)
      const archive = join(output, name)
      if (name.endsWith('.zip')) execFileSync('unzip', ['-q', archive, '-d', extracted])
      else execFileSync('tar', ['-xf', archive, '-C', extracted])
      const files = portableFiles()
      const marker = '.site-generator-portable.json'
      const entries = readdirSync(extracted, { recursive: true }).sort()
      const directories = ['native', ...platforms.map(selected => `native/${selected.platform}-${selected.arch}`)]
      assert.deepEqual(entries, [...files, marker, ...directories].sort())
      const portable = JSON.parse(readFileSync(join(extracted, marker), 'utf8'))
      assert.deepEqual(Object.keys(portable).sort(), ['files', 'format', 'version'])
      assert.equal(portable.format, 1)
      assert.equal(portable.version, manifest.version)
      assert.deepEqual(Object.keys(portable.files).sort(), files)
      assert.equal(readFileSync(join(extracted, 'VERSION'), 'utf8'), `${manifest.version}\n`)
      assert.equal(readFileSync(join(extracted, 'README.md'), 'utf8'), readFileSync(join(root, 'portable/README.md'), 'utf8'))
      for (const file of files) {
        assert.ok(statSync(join(extracted, file)).isFile())
        assert.equal(portable.files[file], createHash('sha256').update(readFileSync(join(extracted, file))).digest('hex'))
        if (file === 'sds-site-generator' || file.startsWith('native/')) {
          assert.equal(statSync(join(extracted, file)).mode & 0o111, 0o111, file)
        }
      }
    }
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test('native archive guides do not link to documentation missing from the distribution', { skip: process.platform === 'win32' }, () => {
  const directory = portableArchiveFixture()
  try {
    const version = metadata(directory).version
    for (const selected of platforms) {
      const archive = join(directory, 'release-artifacts', nativeArchiveName(selected, version))
      const extracted = join(directory, `native extracted ${selected.platform}-${selected.arch}`)
      mkdirSync(extracted)
      if (archive.endsWith('.zip')) execFileSync('unzip', ['-q', archive, '-d', extracted])
      else execFileSync('tar', ['-xf', archive, '-C', extracted])
      const guide = readFileSync(join(extracted, 'README.md'), 'utf8')
      for (const [, target] of guide.matchAll(/\]\(([^)]+)\)/g)) {
        if (/^https?:\/\//.test(target) || target.startsWith('#')) continue
        assert.ok(existsSync(join(extracted, target.split('#')[0])),
          `Dangling guide link in ${selected.platform}/${selected.arch}: ${target}`)
      }
    }
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test('offline native vendor installs and replaces both host archive fixtures with no Node.js/npm', {
  skip: process.platform === 'win32' || !process.env.PORTABLE_SMOKE_BINARY,
}, () => {
  const directory = portableArchiveFixture(process.env.PORTABLE_SMOKE_BINARY)
  try {
    const output = join(directory, 'release-artifacts')
    for (const name of portableArchiveNames(metadata(directory).version)) {
      const archive = join(output, name)
      const extracted = join(directory, `original extracted ${name}`)
      mkdirSync(extracted)
      if (name.endsWith('.zip')) execFileSync('unzip', ['-q', archive, '-d', extracted])
      else execFileSync('tar', ['-xf', archive, '-C', extracted])
      smokePortable(extracted, archive, join(output, 'SHA256SUMS'))
    }
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test('portable Git checkout preserves bundled bytes with autocrlf and permits replacement', {
  skip: process.platform === 'win32' || !existsSync(process.env.PORTABLE_SMOKE_BINARY || executablePath(root)),
}, () => {
  const bootstrap = resolve(process.env.PORTABLE_SMOKE_BINARY || executablePath(root))
  const directory = portableArchiveFixture(bootstrap)
  try {
    const repository = join(directory, 'git checkout')
    const bundle = join(repository, 'tools/site-generator')
    mkdirSync(bundle, { recursive: true })
    const version = metadata(directory).version
    const archive = join(directory, 'release-artifacts', portableArchiveNames(version)[0])
    execFileSync('tar', ['-xf', archive, '-C', bundle])
    const files = [...portableFiles(), '.site-generator-portable.json']
    const original = files.map(file => [file, readFileSync(join(bundle, file))])
    const git = (...args) => execFileSync('git', [
      '-c', 'core.autocrlf=true', '-c', 'core.safecrlf=false', ...args,
    ], { cwd: repository, stdio: 'pipe' })
    writeFileSync(join(repository, '.gitattributes'), '* text=auto\n')
    writeFileSync(join(repository, 'line-endings.txt'), 'checkout conversion enabled\n')
    git('init', '--quiet')
    git('add', '--all')
    rmSync(bundle, { recursive: true })
    rmSync(join(repository, 'line-endings.txt'))
    git('checkout-index', '--all', '--force')
    assert.equal(readFileSync(join(repository, 'line-endings.txt'), 'utf8'), 'checkout conversion enabled\r\n')
    for (const [file, bytes] of original) assert.deepEqual(readFileSync(join(bundle, file)), bytes, file)

    execFileSync(bootstrap, ['vendor', bundle, '--version', version, '--archive', archive, '--replace'], { cwd: root, stdio: 'pipe' })
    for (const [file, bytes] of original) assert.deepEqual(readFileSync(join(bundle, file)), bytes, file)
    assert.equal(execFileSync(join(bundle, 'sds-site-generator'), ['--version'], { encoding: 'utf8' }).trim(),
      `sds-site-generator ${version}`)
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test('portable POSIX launcher selects all Unix targets, preserves arguments and exit status, and diagnoses incomplete bundles', { skip: process.platform === 'win32' }, () => {
  const directory = mkdtempSync(join(root, '.portable launcher test-'))
  try {
    const launcher = join(directory, 'sds-site-generator')
    cpSync(join(root, 'portable/sds-site-generator'), launcher)
    chmodSync(launcher, 0o755)
    const tools = join(directory, 'tools')
    mkdirSync(tools)
    const uname = join(tools, 'uname')
    writeFileSync(uname, '#!/bin/sh\ncase "$1" in -s) printf "%s\\n" "$TEST_SYSTEM";; -m) printf "%s\\n" "$TEST_MACHINE";; esac\n', { mode: 0o755 })
    const launch = (system, machine, args = []) => spawnSync(launcher, args, {
      cwd: root, encoding: 'utf8', env: { ...process.env, PATH: tools, TEST_SYSTEM: system, TEST_MACHINE: machine },
    })

    for (const [system, machine, platform, arch] of [
      ['Darwin', 'arm64', 'darwin', 'arm64'], ['Darwin', 'x86_64', 'darwin', 'x64'],
      ['Linux', 'aarch64', 'linux', 'arm64'], ['Linux', 'x86_64', 'linux', 'x64'],
    ]) {
      const binary = executablePath(directory, selectPlatform(platform, arch))
      mkdirSync(join(binary, '..'), { recursive: true })
      writeFileSync(binary, `#!/bin/sh\nprintf '%s\\n' '${platform}/${arch}' "$@"\nexit 37\n`, { mode: 0o755 })
      const result = launch(system, machine, ['argument with spaces', '', '!*? $value "quotes"'])
      assert.equal(result.status, 37)
      assert.equal(result.stdout, `${platform}/${arch}\nargument with spaces\n\n!*? $value "quotes"\n`)
      chmodSync(binary, 0o644)
      assert.match(launch(system, machine).stderr, /Missing or non-executable portable binary/)
      rmSync(binary)
      assert.match(launch(system, machine).stderr, /Missing or non-executable portable binary/)
    }
    assert.match(launch('FreeBSD', 'x86_64').stderr, /Unsupported platform/)
    assert.match(launch('Linux', 'i686').stderr, /Unsupported architecture/)
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test('portable Windows launcher honors native architecture precedence, arguments, errors, and exit status', { skip: process.platform !== 'win32' }, () => {
  const directory = mkdtempSync(join(root, '.portable windows test-'))
  try {
    const launcher = join(directory, 'sds-site-generator.cmd')
    cpSync(join(root, 'portable/sds-site-generator.cmd'), launcher)
    for (const arch of ['x64', 'arm64']) {
      const binary = executablePath(directory, selectPlatform('win32', arch))
      mkdirSync(join(binary, '..'), { recursive: true })
      cpSync(process.execPath, binary)
    }
    const launch = (machine, nativeMachine, args = []) => {
      // Set simulated architectures after cmd.exe starts, not in its startup environment.
      const line = [
        `set "PROCESSOR_ARCHITECTURE=${machine}"`,
        `set "PROCESSOR_ARCHITEW6432=${nativeMachine || ''}"`,
        [launcher, ...args].map(value => `"${value}"`).join(' '),
      ].join(' && ')
      return spawnSync(process.env.ComSpec, ['/d', '/s', '/c', `"${line}"`], {
        cwd: root, encoding: 'utf8', windowsVerbatimArguments: true,
      })
    }
    const code = 'process.stdout.write(JSON.stringify({binary:process.execPath,args:process.argv.slice(1)}));process.exit(37)'
    for (const [machine, nativeMachine, arch] of [
      ['AMD64', undefined, 'x64'], ['ARM64', undefined, 'arm64'],
      ['x86', 'AMD64', 'x64'], ['x86', 'ARM64', 'arm64'], ['AMD64', 'ARM64', 'arm64'],
    ]) {
      const args = ['argument with spaces', '', 'literal! value']
      const result = launch(machine, nativeMachine, ['-e', code, '--', ...args])
      assert.equal(result.status, 37, result.stderr)
      const output = JSON.parse(result.stdout)
      assert.equal(output.binary.toLowerCase(), executablePath(directory, selectPlatform('win32', arch)).toLowerCase())
      assert.deepEqual(output.args, args)
    }
    assert.match(launch('x86').stderr, /Unsupported architecture/)
    rmSync(executablePath(directory, selectPlatform('win32', 'arm64')))
    assert.match(launch('AMD64', 'ARM64').stderr, /Missing portable binary/)
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test('extracted portable bundle performs native commands with no Node.js on PATH', { skip: !existsSync(executablePath(root)) }, () => {
  const directory = mkdtempSync(join(root, '.portable smoke fixture-'))
  try {
    for (const file of ['sds-site-generator', 'sds-site-generator.cmd']) cpSync(join(root, 'portable', file), join(directory, file))
    chmodSync(join(directory, 'sds-site-generator'), 0o755)
    const binary = executablePath(directory)
    mkdirSync(join(binary, '..'), { recursive: true })
    cpSync(executablePath(root), binary)
    chmodSync(binary, 0o755)
    writeFileSync(join(directory, 'VERSION'), `${metadata().version}\n`)
    smokePortable(directory)
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test('portable POSIX preview exits promptly on SIGINT without leaving an orphan server', {
  skip: process.platform === 'win32' || !existsSync(executablePath(root)), timeout: 15_000,
}, async () => {
  const directory = mkdtempSync(join(root, '.portable preview signal-'))
  let child
  let closed
  const timeout = async (promise, milliseconds, message) => {
    let timer
    try {
      return await Promise.race([promise, new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error(message)), milliseconds)
      })])
    } finally {
      clearTimeout(timer)
    }
  }
  try {
    const launcher = join(directory, 'sds-site-generator')
    cpSync(join(root, 'portable/sds-site-generator'), launcher)
    chmodSync(launcher, 0o755)
    const binary = executablePath(directory)
    mkdirSync(join(binary, '..'), { recursive: true })
    cpSync(executablePath(root), binary)
    chmodSync(binary, 0o755)
    const tools = join(directory, 'tools')
    mkdirSync(tools)
    symlinkSync('/usr/bin/uname', join(tools, 'uname'))
    const env = { ...process.env, PATH: tools }
    for (const command of ['node', 'npm']) {
      assert.equal(spawnSync(command, ['--version'], { cwd: directory, env }).error?.code, 'ENOENT')
    }
    const site = join(directory, 'docs with spaces')
    execFileSync(launcher, ['new', site, '--name', 'Portable preview signal test', '--url', 'https://example.org/docs/'], { cwd: directory, env, stdio: 'pipe' })
    child = spawn(launcher, ['preview', site, '--port', '0'], { cwd: directory, env, stdio: ['ignore', 'pipe', 'pipe'] })
    closed = new Promise((resolve, reject) => {
      child.once('error', reject)
      child.once('close', (code, signal) => resolve({ code, signal }))
    })
    let output = ''
    const ready = new Promise((resolve, reject) => {
      const capture = chunk => {
        output += chunk
        const url = output.match(/http:\/\/(?:127\.0\.0\.1|localhost):\d+\/[^\s]*/)?.[0]
        if (/Preview/i.test(output) && url) resolve(url)
      }
      child.stdout.on('data', capture)
      child.stderr.on('data', capture)
      closed.then(result => reject(new Error(`Preview exited before readiness: ${JSON.stringify(result)}\n${output}`)), reject)
    })
    const url = await timeout(ready, 8_000, 'Preview did not emit its URL promptly.')
    const response = await fetch(url, { signal: AbortSignal.timeout(2_000) })
    assert.equal(response.status, 200)
    assert.match(await response.text(), /Portable preview signal test/)
    assert.equal(child.kill('SIGINT'), true)
    const result = await timeout(closed, 3_000, 'Preview did not stop promptly after SIGINT.')
    assert.ok(result.signal === 'SIGINT' || result.code === 130, JSON.stringify(result))
    assert.throws(() => process.kill(child.pid, 0), error => error.code === 'ESRCH')
    await assert.rejects(fetch(url, { signal: AbortSignal.timeout(1_000) }), 'Preview must not leave a listening orphan server.')
  } finally {
    try {
      if (child && child.exitCode === null && child.signalCode === null) child.kill('SIGKILL')
      if (closed) await timeout(closed, 2_000, 'Could not clean up the specific preview child.')
    } finally {
      rmSync(directory, { recursive: true, force: true })
    }
  }
})

test('native launcher preserves spaced paths and the CLI failure status', { skip: !existsSync(executablePath(root)) }, () => {
  const temporary = mkdtempSync(join(tmpdir(), 'site-generator-cli-'))
  const launcher = fileURLToPath(new URL('../scripts/cli.mjs', import.meta.url))
  try {
    const site = join(temporary, 'docs with spaces')
    run(process.execPath, [launcher, 'new', site, '--name', 'Package test', '--url', 'https://example.org/docs/'])
    run(process.execPath, [launcher, 'check', site, '--strict'])
    run(process.execPath, [launcher, 'build', site])
    assert.ok(existsSync(join(site, 'dist/index.html')))
    assert.throws(() => run(process.execPath, [launcher, 'check', join(temporary, 'missing')], { stdio: 'pipe' }), error => error.status === 1)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('Pages publishes the documentation at root and project URLs without changing its configuration', { skip: !existsSync(executablePath(root)) }, () => {
  const temporary = mkdtempSync(join(tmpdir(), 'site-generator-pages-test-'))
  try {
    for (const file of ['docs-site', 'scripts/cli.mjs', 'scripts/platforms.mjs', 'native']) cpSync(join(root, file), join(temporary, file), { recursive: true })
    const config = readFileSync(join(temporary, 'docs-site/site.toml'), 'utf8')
    for (const url of ['https://example.org/project/', 'https://example.org/']) {
      buildPages(url, temporary)
      const html = readFileSync(join(temporary, 'pages-dist/index.html'), 'utf8')
      assert.ok(html.includes(`href="${url}_site/`) || html.includes(`href="${new URL(url).pathname}_site/`))
      assert.ok(html.includes('Publish documentation from Markdown'))
      assert.ok(html.includes(`href="${new URL(url).pathname}guides/start/getting-started/"`))
      const assets = readFileSync(join(temporary, 'pages-dist/guides/authoring/assets/index.html'), 'utf8')
      assert.ok(assets.includes(`src="${new URL(url).pathname}images/authoring-flow.svg"`))
      assert.ok(existsSync(join(temporary, 'pages-dist/downloads/author-checklist.txt')))
      const nested = readFileSync(join(temporary, 'pages-dist/guides/publishing/team-workflows/index.html'), 'utf8')
      const sidebar = nested.match(/<nav aria-label="Documentation">([\s\S]*?)<\/nav>/)?.[1]
      assert.ok(sidebar, 'nested guide has a documentation sidebar')
      const groups = [...sidebar.matchAll(/<details( open)?><summary><span class="sds-sr-only">Toggle (.*?) navigation<\/span><\/summary>/g)]
      assert.deepEqual(groups.map(group => [group[2], Boolean(group[1])]), [
        ['Start here', false],
        ['Write content', false],
        ['Publish and operate', true],
        ['Maintain and migrate', false],
      ])
      assert.ok(sidebar.includes(`href="${new URL(url).pathname}guides/publishing/team-workflows/" aria-current="page"`))
      assert.deepEqual(JSON.parse(readFileSync(join(temporary, 'pages-dist/_site/diagnostics.json'), 'utf8')), [])
      assert.ok(existsSync(join(temporary, 'pages-dist/.nojekyll')))
      assert.equal(readFileSync(join(temporary, 'docs-site/site.toml'), 'utf8'), config)
    }
    assert.throws(() => buildPages('http://example.org/', temporary), /HTTPS/)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('npm tarball supports offline installation and repo-local documentation scripts', { skip: !existsSync(executablePath(root)) || !process.env.npm_execpath }, () => {
  const temporary = mkdtempSync(join(tmpdir(), 'site-generator-install-'))
  try {
    const source = join(temporary, 'source')
    const manifest = metadata()
    for (const file of ['package.json', ...manifest.files]) cpSync(join(root, file), join(source, file), { recursive: true })
    const report = JSON.parse(run(process.execPath, [process.env.npm_execpath, 'pack', '--ignore-scripts', '--json'], { cwd: source, encoding: 'utf8', stdio: 'pipe' }))
    const entries = Array.isArray(report) ? report : Object.values(report)
    assert.equal(entries.length, 1)
    const packed = entries[0]
    const files = new Set(packed.files.map(file => file.path))
    assert.ok(files.has(`native/${process.platform}-${process.arch}/${selectPlatform().executable}`))
    for (const file of ['LICENSE', 'scripts/cli.mjs', 'scripts/platforms.mjs', 'vendor/sds-lite/LICENSE', 'vendor/lucide-LICENSE', 'assets/highlight-LICENSE.txt']) assert.ok(files.has(file))
    assert.ok(!files.has('Cargo.toml'))
    const installation = join(temporary, 'installation')
    run(process.execPath, [join(root, 'scripts/cli.mjs'), 'new', installation, '--url', 'https://example.org/my-docs/'], { stdio: 'pipe' })
    writeFileSync(join(installation, 'package.json'), JSON.stringify({
      name: 'my-docs',
      private: true,
      scripts: {
        dev: 'sds-site-generator preview .',
        check: 'sds-site-generator check . --strict',
        build: 'sds-site-generator build .',
      },
    }))
    run(process.execPath, [process.env.npm_execpath, 'install', '--prefix', installation, '--save-dev', '--save-exact', '--ignore-scripts', '--offline', '--no-audit', '--no-fund', join(source, packed.filename)], { stdio: 'pipe' })
    const version = run(process.execPath, [process.env.npm_execpath, 'exec', '--offline', '--', 'sds-site-generator', '--version'], { cwd: installation, encoding: 'utf8', stdio: 'pipe' }).trim()
    assert.equal(version, `sds-site-generator ${manifest.version}`)
    const consumer = JSON.parse(readFileSync(join(installation, 'package.json'), 'utf8'))
    assert.equal(readFileSync(join(installation, 'node_modules', manifest.name, 'LICENSE'), 'utf8'), readFileSync(join(root, 'LICENSE'), 'utf8'))
    assert.ok(Object.hasOwn(consumer.devDependencies, manifest.name))
    for (const command of ['check', 'build']) run(process.execPath, [process.env.npm_execpath, 'run', command], { cwd: installation, stdio: 'pipe' })
    const previewHelp = run(process.execPath, [process.env.npm_execpath, 'run', 'dev', '--', '--help'], { cwd: installation, encoding: 'utf8', stdio: 'pipe' })
    assert.match(previewHelp, /--port/)
    assert.ok(existsSync(join(installation, 'dist/index.html')))
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
})

test('portable Windows workflow extracts both formats with system tar rather than PATH tar', { skip: process.platform === 'win32' }, () => {
  const directory = mkdtempSync(join(root, '.portable extractor test-'))
  try {
    const workflow = parseYaml(readFileSync(join(root, '.github/workflows/check.yml'), 'utf8'))
    const script = workflow.jobs.portable.steps.find(step => step.run?.includes('smoke-portable')).run
    const tools = join(directory, 'tools')
    const system = join(directory, 'Windows/System32')
    mkdirSync(tools, { recursive: true })
    mkdirSync(system, { recursive: true })
    mkdirSync(join(directory, 'release-artifacts'))
    for (const format of ['tar.gz', 'zip']) {
      writeFileSync(join(directory, 'release-artifacts', `sds-site-generator-portable-v1.2.3.${format}`), format)
    }
    writeFileSync(join(tools, 'node'), `#!/bin/sh
if [ "$2" = version ]; then
  printf '1.2.3\\n'
else
  test "$(cat "$3/extracted")" = "$(cat "$4")"
fi
`, { mode: 0o755 })
    writeFileSync(join(tools, 'tar'), '#!/bin/sh\nprintf "Unexpected PATH tar invocation\\n" >&2\nexit 99\n', { mode: 0o755 })
    writeFileSync(join(tools, 'cygpath'), '#!/bin/sh\nprintf "%s\\n" "$1"\n', { mode: 0o755 })
    writeFileSync(join(system, 'tar.exe'), '#!/bin/sh\ncat "$2" > "$4/extracted"\n', { mode: 0o755 })
    const result = spawnSync('bash', ['-e', '-c', script], {
      cwd: directory,
      env: { ...process.env, PATH: `${tools}${delimiter}${process.env.PATH}`, RUNNER_OS: 'Windows', SYSTEMROOT: join(directory, 'Windows') },
      encoding: 'utf8',
    })
    assert.equal(result.status, 0, result.stderr)
    for (const format of ['tar.gz', 'zip']) {
      assert.equal(readFileSync(join(directory, `portable extracted ${format}/extracted`), 'utf8'), format)
    }
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test('workflows use direct PR checks, tested release artifacts, and isolated Pages permissions', () => {
  const workflows = Object.fromEntries(['check', 'release', 'pages', 'prepare-release', 'recover-release'].map(name => [name, parseYaml(readFileSync(join(root, `.github/workflows/${name}.yml`), 'utf8'))]))
  assert.ok(Object.hasOwn(workflows.check.on, 'pull_request'))
  assert.ok(Object.hasOwn(workflows.check.on, 'workflow_call'))
  assert.ok(Object.hasOwn(workflows.check.on, 'workflow_dispatch'))
  assert.deepEqual(workflows.check.on.push.branches, ['hotfix/v*'], 'main merges must not duplicate PR checks or the release build')
  assert.equal(workflows.release.jobs.build.uses, './.github/workflows/check.yml')
  assert.equal(workflows.release.jobs.build.with.commit, '${{ github.event.pull_request.merge_commit_sha }}')
  assert.deepEqual(workflows.release.on.pull_request.types, ['closed'])
  assert.equal(workflows.release['run-name'], 'Publish release PR #${{ github.event.pull_request.number }}', 'recovery must identify publication runs by their PR number')
  assert.equal(workflows.release.on.push, undefined)
  assert.equal(workflows.pages.on.push, undefined)
  assert.deepEqual(workflows.pages.on.workflow_run.workflows, ['Automatic - Publish Release'])
  assert.equal(workflows.release.jobs.publish.concurrency.group, workflows['prepare-release'].jobs.prepare.concurrency.group)
  assert.equal(workflows.release.jobs.publish.concurrency.group, workflows['recover-release'].jobs.recover.concurrency.group)
  for (const job of Object.values(workflows.check.jobs)) {
    for (const step of job.steps || []) {
      if (step.uses?.startsWith('actions/checkout@')) assert.equal(step.with.ref, '${{ inputs.commit || github.sha }}')
    }
  }
  assert.equal(workflows.release.jobs.publish.permissions.packages, 'write')
  assert.equal(workflows.pages.jobs.build.permissions.pages, 'read')
  assert.equal(workflows.pages.jobs.deploy.permissions.pages, 'write')
  assert.equal(workflows.pages.jobs.deploy.permissions['id-token'], 'write')
  assert.ok(workflows.check.jobs.browser.steps.some(step => step.run === 'npm run test:components' && step['working-directory'] === 'tools'), 'interactive component regressions must block CI')
  const nativeCommands = workflows.check.jobs.native.steps.map(step => step.run)
  const developerBuild = nativeCommands.indexOf('npm run build')
  assert.ok(developerBuild >= 0, 'the native matrix must exercise the developer build command')
  const distributionStage = nativeCommands.indexOf('node scripts/package.mjs stage "target/$RUST_TARGET/release/$EXECUTABLE"')
  assert.ok(developerBuild < distributionStage, 'the host developer build must not replace the final target-specific distribution binary')
  const rebuildCommands = ['npm test', 'npm run build', 'npm run build:generator']
  assert.ok(nativeCommands.slice(distributionStage + 1).every(command => !rebuildCommands.includes(command)), 'native artifact checks must not rebuild the host executable')
  assert.ok(workflows.check.jobs.package.steps.every(step => !rebuildCommands.includes(step.run)), 'release assembly must preserve the downloaded native executables')
  const portable = workflows.check.jobs.portable
  assert.deepEqual(portable.needs, ['plan', 'package'])
  assert.equal(portable['runs-on'], workflows.check.jobs.native['runs-on'])
  assert.equal(portable.strategy.matrix, workflows.check.jobs.native.strategy.matrix)
  assert.ok(portable.steps.some(step => step.with?.name === 'release-bundle'))
  const portableSmoke = portable.steps.find(step => step.run?.includes('smoke-portable'))
  assert.match(portableSmoke.run, /for format in tar\.gz zip/)
  assert.match(portableSmoke.run, /unzip -q/)
  assert.match(portableSmoke.run, /tar -xf/)
  assert.match(portableSmoke.run, /smoke-portable "\$destination" "\$archive" "\$PWD\/release-artifacts\/SHA256SUMS"/)
  assert.ok(workflows.check.jobs.required.needs.includes('portable'))
  assert.equal(workflows.check.jobs.required.steps[0].env.PORTABLE_RESULT, '${{ needs.portable.result }}')
  assert.match(workflows.check.jobs.required.steps[0].run, /"\$PORTABLE_RESULT" != success/)
  for (const workflow of Object.values(workflows)) {
    assert.ok(!Object.hasOwn(workflow.on, 'pull_request_target'))
    for (const job of Object.values(workflow.jobs)) {
      for (const step of job.steps || []) {
        if (step.uses) assert.match(step.uses, /@[a-f0-9]{40}$/)
      }
    }
  }
})