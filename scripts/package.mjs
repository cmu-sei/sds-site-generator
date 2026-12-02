import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { chmodSync, copyFileSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { delimiter, isAbsolute, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import semver from 'semver'
import { parse, stringify } from 'smol-toml'
import { archiveNames, executablePath, nativeArchiveName, platforms, portableArchiveNames, portableFiles, selectPlatform } from './platforms.mjs'

export const root = fileURLToPath(new URL('../', import.meta.url))

export function metadata(directory = root) {
  const manifest = JSON.parse(readFileSync(join(directory, 'package.json'), 'utf8'))
  const cargo = parse(readFileSync(join(directory, 'Cargo.toml'), 'utf8'))
  if (semver.valid(manifest.version) !== manifest.version || manifest.version !== cargo.package.version) {
    throw new Error('package.json and Cargo.toml must have the same valid release version.')
  }
  if (!/^@[a-z0-9][a-z0-9-]*\/[a-z0-9][a-z0-9-]*$/.test(manifest.name)) {
    throw new Error('Use a scoped GitHub Packages name, such as @cmu-sei/sds-site-generator.')
  }
  if (manifest.publishConfig?.registry !== 'https://npm.pkg.github.com') {
    throw new Error('The package registry must be https://npm.pkg.github.com.')
  }
  return manifest
}

export function releaseIdentity(tag, owner, directory = root) {
  const manifest = metadata(directory)
  if (tag !== `v${manifest.version}`) throw new Error('The release tag must match the Cargo and npm version exactly.')
  if (!manifest.name.startsWith(`@${owner.toLowerCase()}/`)) throw new Error('The npm scope must match the GitHub repository owner.')
  const prerelease = semver.prerelease(manifest.version)
  if (prerelease && !/^beta\.[1-9]\d*$/.test(prerelease.join('.'))) throw new Error('Only beta.N prereleases are supported.')
  return { version: manifest.version, distTag: prerelease ? 'beta' : 'latest' }
}

export function run(command, args, options = {}) {
  return execFileSync(command, args, { cwd: root, stdio: 'inherit', ...options })
}

export function runCargo(args, options = {}) {
  try {
    return run('cargo', args, options)
  } catch (error) {
    if (error.code !== 'ENOENT') throw error
  }
  const env = options.env || process.env
  const extension = process.platform === 'win32' ? '.exe' : ''
  let bin = join(env.CARGO_HOME || join(homedir(), '.cargo'), 'bin')
  let standalone = false
  if (!existsSync(join(bin, `cargo${extension}`))) {
    const rustupHome = env.RUSTUP_HOME || join(homedir(), '.rustup')
    const toolchains = join(rustupHome, 'toolchains')
    const settings = join(rustupHome, 'settings.toml')
    const selected = env.RUSTUP_TOOLCHAIN || (existsSync(settings) ? parse(readFileSync(settings, 'utf8')).default_toolchain : undefined)
    if (selected !== undefined && (typeof selected !== 'string' || !selected)) throw new Error('Invalid default Rust toolchain in rustup settings.toml.')
    const directory = selected && (isAbsolute(selected) ? selected : join(toolchains, selected))
    const channel = selected || 'stable'
    let candidates = []
    if (directory && existsSync(directory)) candidates = [join(directory, 'bin')]
    else if (!isAbsolute(channel) && existsSync(toolchains)) {
      candidates = readdirSync(toolchains)
        .filter(name => name === channel || name.startsWith(`${channel}-`))
        .map(name => join(toolchains, name, 'bin'))
    }
    const installed = candidates.filter(bin => ['cargo', 'rustc'].every(name => existsSync(join(bin, `${name}${extension}`))))
    if (installed.length > 1) throw new Error(`Multiple ${channel} Rust toolchains found. Select one with RUSTUP_TOOLCHAIN or add rustup to PATH.`)
    if (!installed.length) throw new Error(selected
      ? `Rust toolchain "${selected}" is not installed. Install it with rustup toolchain install ${selected}, then run npm run build:generator again.`
      : 'Rust is required to build from source. Install it from https://rustup.rs, then run npm run build:generator again.')
    bin = installed[0]
    standalone = true
  }
  const pathKey = Object.keys(env).find(key => key.toLowerCase() === 'path') || 'PATH'
  const childEnv = { ...env, [pathKey]: [bin, env[pathKey]].filter(Boolean).join(delimiter) }
  if (standalone) {
    const library = join(bin, '..', 'lib')
    if (process.platform === 'win32') childEnv[pathKey] = [bin, library, env[pathKey]].filter(Boolean).join(delimiter)
    else {
      const libraryKey = process.platform === 'darwin' ? 'DYLD_FALLBACK_LIBRARY_PATH' : 'LD_LIBRARY_PATH'
      const defaults = process.platform === 'darwin' ? [join(homedir(), 'lib'), '/usr/local/lib', '/usr/lib'].join(delimiter) : ''
      childEnv[libraryKey] = [library, childEnv[libraryKey] ?? defaults].filter(Boolean).join(delimiter)
    }
  }
  return run(join(bin, `cargo${extension}`), args, { ...options, env: childEnv })
}

function verifyHostBinary(binary) {
  const expected = `sds-site-generator ${metadata().version}`
  const actual = run(binary, ['--version'], { encoding: 'utf8', stdio: 'pipe' }).trim()
  if (actual !== expected) throw new Error(`Expected ${expected}; binary reports ${actual}.`)
}

export function verifyBundle(directory = root) {
  metadata(directory)
  for (const selected of platforms) {
    const binary = executablePath(directory, selected)
    if (!existsSync(binary) || !statSync(binary).isFile() || statSync(binary).size === 0) {
      throw new Error(`Missing release binary: ${selected.platform}/${selected.arch}. Build all six targets before packing.`)
    }
    if (selected.platform !== 'win32' && !(statSync(binary).mode & 0o111)) {
      throw new Error(`Binary is not executable: ${selected.platform}/${selected.arch}.`)
    }
  }
  for (const file of ['LICENSE', 'scripts/cli.mjs', 'scripts/platforms.mjs', 'vendor/sds-lite/LICENSE', 'vendor/lucide-LICENSE', 'assets/highlight-LICENSE.txt']) {
    if (!existsSync(join(directory, file))) throw new Error(`Missing package file: ${file}.`)
  }
  if (directory === root) verifyHostBinary(executablePath(root))
}

function stage(binary) {
  verifyHostBinary(binary)
  const destination = executablePath(root)
  mkdirSync(join(destination, '..'), { recursive: true })
  const temporary = mkdtempSync(join(destination, '..', '.stage-'))
  try {
    const staged = join(temporary, selectPlatform().executable)
    copyFileSync(binary, staged)
    chmodSync(staged, 0o755)
    renameSync(staged, destination)
    verifyHostBinary(destination)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
}

export function buildPages(baseUrl, directory = root) {
  const url = new URL(baseUrl)
  if (url.protocol !== 'https:' || url.search || url.hash) throw new Error('Pages needs a clean HTTPS deployment URL.')
  if (!url.pathname.endsWith('/')) url.pathname += '/'
  const output = join(directory, 'pages-dist')
  if (existsSync(output) && !existsSync(join(output, '.site-generator-output'))) {
    throw new Error('Refusing to replace a pages-dist directory not owned by the generator.')
  }
  const temporary = mkdtempSync(join(directory, '.site-generator-pages-'))
  try {
    const site = join(temporary, 'site')
    const documentation = join(directory, 'docs-site')
    cpSync(documentation, site, { recursive: true, filter: source => source !== join(documentation, 'dist') })
    const config = parse(readFileSync(join(site, 'site.toml'), 'utf8'))
    config.url = url.href
    writeFileSync(join(site, 'site.toml'), stringify(config))
    const launcher = join(directory, 'scripts/cli.mjs')
    run(process.execPath, [launcher, 'check', site, ...(config.compatibility === true ? [] : ['--strict'])])
    run(process.execPath, [launcher, 'build', site])
    rmSync(output, { recursive: true, force: true })
    cpSync(join(site, 'dist'), output, { recursive: true })
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
}

export function archives(directory = root) {
  verifyBundle(directory)
  const manifest = metadata(directory)
  const output = join(directory, 'release-artifacts')
  mkdirSync(output, { recursive: true })
  const tarball = `${manifest.name.slice(1).replace('/', '-')}-${manifest.version}.tgz`
  copyFileSync(join(directory, tarball), join(output, tarball))
  for (const selected of platforms) {
    const temporary = mkdtempSync(join(directory, '.site-generator-archive-'))
    try {
      const files = [selected.executable, 'README.md', 'SDS-Lite-LICENSE.txt', 'Lucide-LICENSE.txt', 'highlight-LICENSE.txt', 'LICENSE']
      copyFileSync(executablePath(directory, selected), join(temporary, selected.executable))
      chmodSync(join(temporary, selected.executable), 0o755)
      copyFileSync(join(directory, 'portable/README.md'), join(temporary, files[1]))
      copyFileSync(join(directory, 'vendor/sds-lite/LICENSE'), join(temporary, files[2]))
      copyFileSync(join(directory, 'vendor/lucide-LICENSE'), join(temporary, files[3]))
      copyFileSync(join(directory, 'assets/highlight-LICENSE.txt'), join(temporary, files[4]))
      copyFileSync(join(directory, 'LICENSE'), join(temporary, files[5]))
      const archive = join(output, nativeArchiveName(selected, manifest.version))
      if (existsSync(archive)) rmSync(archive)
      run(selected.platform === 'win32' ? 'zip' : 'tar', selected.platform === 'win32' ? ['-q', '-X', archive, ...files] : ['-czf', archive, ...files], { cwd: temporary, env: { ...process.env, COPYFILE_DISABLE: '1' } })
    } finally {
      rmSync(temporary, { recursive: true, force: true })
    }
  }
  const temporary = mkdtempSync(join(directory, '.site-generator-portable-'))
  try {
    const sources = {
      '.gitattributes': 'portable/.gitattributes',
      'sds-site-generator': 'portable/sds-site-generator',
      'sds-site-generator.cmd': 'portable/sds-site-generator.cmd',
      'README.md': 'portable/README.md',
      'LICENSE': 'LICENSE',
      'SDS-Lite-LICENSE.txt': 'vendor/sds-lite/LICENSE',
      'Lucide-LICENSE.txt': 'vendor/lucide-LICENSE',
      'highlight-LICENSE.txt': 'assets/highlight-LICENSE.txt',
    }
    const files = portableFiles()
    const hashes = {}
    for (const file of files) {
      const destination = join(temporary, file)
      mkdirSync(join(destination, '..'), { recursive: true })
      if (file === 'VERSION') writeFileSync(destination, `${manifest.version}\n`)
      else copyFileSync(join(directory, sources[file] || file), destination)
      chmodSync(destination, file === 'sds-site-generator' || file.startsWith('native/') ? 0o755 : 0o644)
      hashes[file] = createHash('sha256').update(readFileSync(destination)).digest('hex')
    }
    const marker = '.site-generator-portable.json'
    writeFileSync(join(temporary, marker), `${JSON.stringify({ format: 1, version: manifest.version, files: hashes }, null, 2)}\n`)
    for (const name of portableArchiveNames(manifest.version)) {
      const archive = join(output, name)
      rmSync(archive, { force: true })
      const zip = name.endsWith('.zip')
      run(zip ? 'zip' : 'tar', zip ? ['-q', '-X', archive, marker, ...files] : ['-czf', archive, marker, ...files], { cwd: temporary, env: { ...process.env, COPYFILE_DISABLE: '1' } })
    }
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
  const files = archiveNames(manifest.version, manifest.name)
  writeFileSync(join(output, 'SHA256SUMS'), files.map(file => `${createHash('sha256').update(readFileSync(join(output, file))).digest('hex')}  ${file}\n`).join(''))
}

function verifyPortableOwnership(directory, version) {
  const marker = '.site-generator-portable.json'
  const bytes = readFileSync(join(directory, marker))
  const manifest = JSON.parse(bytes)
  const files = portableFiles()
  const directories = ['native', ...platforms.map(selected => `native/${selected.platform}-${selected.arch}`)]
  const expected = [...files, marker, ...directories].sort()
  const entries = readdirSync(directory, { recursive: true }).map(name => name.replaceAll('\\', '/')).sort()
  if (manifest.format !== 1 || manifest.version !== version ||
      JSON.stringify(Object.keys(manifest.files).sort()) !== JSON.stringify(files) ||
      JSON.stringify(entries) !== JSON.stringify(expected)) throw new Error('Portable manifest ownership or exact contents mismatch.')
  for (const name of [...files, marker]) {
    if (!lstatSync(join(directory, name)).isFile()) throw new Error(`Portable file is not regular: ${name}`)
    if (name !== marker && manifest.files[name] !== createHash('sha256').update(readFileSync(join(directory, name))).digest('hex')) {
      throw new Error(`Portable manifest hash mismatch: ${name}`)
    }
  }
  if (readFileSync(join(directory, 'VERSION'), 'utf8') !== `${version}\n`) throw new Error('Portable VERSION mismatch.')
  return bytes
}

export function smokePortable(directory, archive, checksumFile) {
  const temporary = mkdtempSync(join(root, '.portable smoke-'))
  try {
    const bin = join(temporary, 'tools')
    mkdirSync(bin)
    if (process.platform !== 'win32') symlinkSync('/usr/bin/uname', join(bin, 'uname'))
    const env = { ...process.env }
    for (const key of Object.keys(env)) if (key.toLowerCase() === 'path') delete env[key]
    env.PATH = bin
    for (const command of ['node', 'npm']) {
      const probe = spawnSync(command, ['--version'], { cwd: temporary, env })
      if (probe.error?.code !== 'ENOENT') throw new Error(`Portable smoke PATH must not provide ${command}.`)
    }
    const launch = (args, bundle = directory) => {
      const options = { cwd: temporary, env, encoding: 'utf8' }
      if (process.platform !== 'win32') return spawnSync(join(bundle, 'sds-site-generator'), args, options)
      const line = [join(bundle, 'sds-site-generator.cmd'), ...args].map(value => `"${value}"`).join(' ')
      return spawnSync(process.env.ComSpec || join(process.env.SystemRoot, 'System32/cmd.exe'),
        ['/d', '/s', '/c', `"${line}"`], { ...options, windowsVerbatimArguments: true })
    }
    const succeed = (args, bundle = directory) => {
      const result = launch(args, bundle)
      if (result.error) throw result.error
      if (result.status !== 0) throw new Error(`Portable ${args[0]} failed (${result.status}): ${result.stderr}`)
      return result.stdout.trim()
    }
    const version = readFileSync(join(directory, 'VERSION'), 'utf8').trim()
    const exercise = (bundle, name) => {
      if (succeed(['--version'], bundle) !== `sds-site-generator ${version}`) throw new Error('Portable version mismatch.')
      const site = join(temporary, name)
      succeed(['new', site, '--name', 'Portable smoke test', '--url', 'https://example.org/docs/'], bundle)
      succeed(['check', site, '--strict'], bundle)
      succeed(['build', site], bundle)
      if (!existsSync(join(site, 'dist/index.html'))) throw new Error('Portable build did not produce index.html.')
    }
    exercise(directory, 'docs with spaces')
    const args = ['check', join(temporary, 'missing site')]
    const direct = spawnSync(executablePath(directory), args, { cwd: temporary, env, encoding: 'utf8' })
    const wrapped = launch(args)
    if (direct.error || wrapped.error || !direct.status || wrapped.status !== direct.status ||
        wrapped.stderr !== direct.stderr) throw new Error('Portable launcher did not propagate the native failure.')
    if (archive) {
      const owner = verifyPortableOwnership(directory, version)
      const target = join(temporary, 'vendored bundle with spaces')
      const vendor = ['vendor', target, '--archive', resolve(archive), '--checksum-file',
        resolve(checksumFile || join(archive, '..', 'SHA256SUMS')), '--version', version]
      succeed(vendor)
      if (!owner.equals(verifyPortableOwnership(target, version))) throw new Error('Vendored ownership manifest differs from the original.')
      exercise(target, 'vendored docs with spaces')
      const collision = launch(vendor)
      if (collision.error || collision.status === null || collision.status === 0) throw new Error('Vendor must refuse a collision without --replace.')
      if (!owner.equals(verifyPortableOwnership(target, version))) throw new Error('Vendor collision changed the owned bundle.')
      const selfReplacement = launch([...vendor, '--replace'], target)
      if (selfReplacement.error || selfReplacement.status === null || selfReplacement.status === 0 ||
          !/running generator/i.test(selfReplacement.stderr)) throw new Error('Vendor must refuse replacing the running generator.')
      if (!owner.equals(verifyPortableOwnership(target, version))) throw new Error('Refused self-replacement changed the owned bundle.')
      succeed([...vendor, '--replace'])
      if (!owner.equals(verifyPortableOwnership(target, version))) throw new Error('Vendor replacement changed manifest ownership.')
      exercise(target, 'replacement docs with spaces')
    }
    console.log(`Portable${archive ? ' archive/vendor' : ''} smoke passed: ${process.platform}/${process.arch} (Node.js/npm absent from child PATH).`)
  } finally {
    rmSync(temporary, { recursive: true, force: true })
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const [command, ...args] = process.argv.slice(2)
    const [argument] = args
    metadata()
    if (command === 'matrix') console.log(JSON.stringify({ include: platforms.map(selected => ({ ...selected, name: `${selected.platform}-${selected.arch}` })) }))
    else if (command === 'version') console.log(metadata().version)
    else if (command === 'release') console.log(JSON.stringify(releaseIdentity(argument, process.env.GITHUB_REPOSITORY_OWNER || '')))
    else if (command === 'build') {
      runCargo(['build', '--release', '--locked'])
      stage(join(root, 'target/release', selectPlatform().executable))
    } else if (command === 'test') runCargo(['test', '--all-targets', '--locked', ...args])
    else if (command === 'stage' && argument) stage(resolve(argument))
    else if (command === 'permissions') {
      for (const selected of platforms) chmodSync(executablePath(root, selected), 0o755)
    } else if (command === 'verify') verifyBundle()
    else if (command === 'archives') archives()
    else if (command === 'smoke-portable' && argument) smokePortable(resolve(argument), args[1], args[2])
    else if (command === 'pages' && argument) buildPages(argument)
    else throw new Error('Usage: package.mjs build | test [cargo test arguments] | stage <binary> | permissions | verify | matrix | version | release <tag> | archives | smoke-portable <extracted-dir> [archive [checksum-file]] | pages <url>')
  } catch (error) {
    console.error(error.message)
    process.exitCode = 1
  }
}