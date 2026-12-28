// Writes what the package managers read to install a release, from the checksums the release publishes: a Homebrew
// formula, a Scoop manifest and the three files of a winget manifest. Each names the archives of the release and their
// SHA-256, which the package manager checks before it installs anything.
//
// Usage: node scripts/install-channels.mjs <version> <SHA256SUMS> <output directory> [<base URL of the archives>]
//   writes  homebrew/Formula/mimicway.rb
//           scoop/bucket/mimicway.json
//           winget/manifests/e/Eoth/Mimicway/<version>/Eoth.Mimicway{,.installer,.locale.en-US}.yaml
// The base URL is the one of the GitHub release unless a test serves the archives itself.
// The release workflow installs with them (scripts/check-channels.sh), in its rehearsals too, then pushes each to its own
// repository (scripts/publish-channel.sh). <version> is a commit in a rehearsal, as in the names of its archives.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const REPOSITORY = 'https://github.com/Eoth/mimicway';
const DESCRIPTION = 'Mock or proxy any HTTP API, rule by rule, from a web UI';
const WINDOWS = 'x86_64-pc-windows-msvc';

/** The SHA-256 of each file of a `sha256sum` listing, by its name. */
export function readSums(text) {
  const sums = new Map();
  for (const line of text.split('\n').filter(Boolean)) {
    const [, sum, name] = /^([0-9a-f]{64}) [ *](\S+)$/.exec(line) ?? [];
    if (!sum) throw new Error(`not a line of sha256sum: ${line}`);
    sums.set(name, sum);
  }
  return sums;
}

/** The files to write, by their path. */
export function channels(version, sums, base = `${REPOSITORY}/releases/download/v${version}`) {
  if (!/^[0-9a-z.]+$/.test(version)) throw new Error(`not a version: ${version}`);
  const archive = (target) => {
    const name = `mimicway-${version}-${target}.${target === WINDOWS ? 'zip' : 'tar.gz'}`;
    const sum = sums.get(name);
    if (!sum) throw new Error(`the checksums have no ${name}`);
    return { url: `${base}/${name}`, sum };
  };
  const winget = `winget/manifests/e/Eoth/Mimicway/${version}/Eoth.Mimicway`;
  return {
    'homebrew/Formula/mimicway.rb': formula(version, archive),
    'scoop/bucket/mimicway.json': scoop(version, archive(WINDOWS)),
    ...wingetFiles(winget, version, archive(WINDOWS)),
  };
}

function formula(version, archive) {
  const source = (target) => {
    const { url, sum } = archive(target);
    return `      url "${url}"\n      sha256 "${sum}"`;
  };
  return `class Mimicway < Formula
  desc "${DESCRIPTION}"
  homepage "${REPOSITORY}"
  version "${version}"
  license "MIT"

  on_macos do
    on_arm do
${source('aarch64-apple-darwin')}
    end
    on_intel do
${source('x86_64-apple-darwin')}
    end
  end

  on_linux do
    on_arm do
${source('aarch64-unknown-linux-musl')}
    end
    on_intel do
${source('x86_64-unknown-linux-musl')}
    end
  end

  def install
    bin.install "mimicway"
  end

  service do
    run [opt_bin/"mimicway"]
    environment_variables DATA_PATH: var/"mimicway"
    keep_alive true
  end

  test do
    assert_match "Mimicway #{version}", shell_output("#{bin}/mimicway report")
  end
end
`;
}

function scoop(version, { url, sum }) {
  const folder = `mimicway-${version}-${WINDOWS}`;
  const next = `mimicway-$version-${WINDOWS}`;
  const manifest = {
    version,
    description: DESCRIPTION,
    homepage: REPOSITORY,
    license: 'MIT',
    architecture: { '64bit': { url, hash: sum, extract_dir: folder } },
    bin: 'mimicway.exe',
    checkver: { github: REPOSITORY },
    autoupdate: {
      architecture: {
        '64bit': { url: `${REPOSITORY}/releases/download/v$version/${next}.zip`, extract_dir: next },
      },
      hash: { url: '$baseurl/SHA256SUMS' },
    },
  };
  return `${JSON.stringify(manifest, null, 4)}\n`;
}

function wingetFiles(place, version, { url, sum }) {
  const file = (type, lines) =>
    [
      `# yaml-language-server: $schema=https://aka.ms/winget-manifest.${type}.1.9.0.schema.json`,
      'PackageIdentifier: Eoth.Mimicway',
      // Quoted: a version is a text, which YAML would otherwise be free to read as a number.
      `PackageVersion: "${version}"`,
      ...lines,
      `ManifestType: ${type}`,
      'ManifestVersion: 1.9.0',
      '',
    ].join('\n');
  return {
    [`${place}.yaml`]: file('version', ['DefaultLocale: en-US']),
    [`${place}.installer.yaml`]: file('installer', [
      'InstallerType: zip',
      'NestedInstallerType: portable',
      'NestedInstallerFiles:',
      `  - RelativeFilePath: mimicway-${version}-${WINDOWS}\\mimicway.exe`,
      '    PortableCommandAlias: mimicway',
      'Installers:',
      '  - Architecture: x64',
      `    InstallerUrl: ${url}`,
      `    InstallerSha256: ${sum.toUpperCase()}`,
    ]),
    [`${place}.locale.en-US.yaml`]: file('defaultLocale', [
      'PackageLocale: en-US',
      'Publisher: Eoth',
      'PublisherUrl: https://github.com/Eoth',
      'PackageName: Mimicway',
      `PackageUrl: ${REPOSITORY}`,
      'License: MIT',
      `LicenseUrl: ${REPOSITORY}/blob/v${version}/LICENSE`,
      `ShortDescription: ${DESCRIPTION}`,
      'Moniker: mimicway',
      'Tags: [api, http, mock, proxy, testing]',
      `ReleaseNotesUrl: ${REPOSITORY}/releases/tag/v${version}`,
    ]),
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [version, sums, out, base] = process.argv.slice(2);
  if (!out) {
    console.error('usage: install-channels.mjs <version> <SHA256SUMS> <output directory> [<base URL of the archives>]');
    process.exit(2);
  }
  for (const [name, content] of Object.entries(channels(version, readSums(readFileSync(sums, 'utf8')), base))) {
    mkdirSync(path.dirname(path.join(out, name)), { recursive: true });
    writeFileSync(path.join(out, name), content);
    console.log(path.join(out, name));
  }
}
