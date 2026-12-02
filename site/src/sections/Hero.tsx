import { CopyBlock } from '../components/CopyBlock'
import { BREW, RELEASES, REPO, SCOOP } from '../links'
import { useReleaseInfo } from '../release'
import type { Release } from '../useRelease'

type Os = 'mac' | 'windows' | 'linux'

export function Hero() {
  const { release, platform } = useReleaseInfo()
  const os: Os = platform === 'windows' ? 'windows' : platform === 'linux' ? 'linux' : 'mac'
  const primary = primaryDownload(release, os)
  const install = os === 'windows' ? { label: 'Scoop', text: SCOOP } : { label: 'Homebrew', text: BREW }
  return (
    <section className="wrap grid grid-cols-1 items-center gap-10 pb-[var(--space-block)] pt-8 lg:grid-cols-[1.05fr_0.95fr] lg:gap-16 lg:pt-16">
      <div className="min-w-0">
        <p className="label rise inline-flex items-center gap-2 rounded-lg border border-line bg-card px-2.5 py-1 text-ink-2">
          <span className="size-1.5 rounded-full bg-android-deep" aria-hidden="true" />
          Open source · Apache-2.0
        </p>
        <h1 className="display rise mt-5 text-[clamp(2rem,6.4vw,3.75rem)]" style={{ ['--i' as string]: 1 }}>
          Mirror and control your Android phone from your desktop.
        </h1>
        <p className="rise mt-5 max-w-xl text-lg text-ink-2" style={{ ['--i' as string]: 2 }}>
          Handset is a native app that speaks the scrcpy protocol. Click to touch, type on your keyboard, capture
          screenshots and recordings in a real device frame, and share the screen with a link. No account, no
          telemetry.
        </p>
        <div className="rise mt-8 flex flex-col gap-3 sm:flex-row sm:flex-wrap sm:items-center" style={{ ['--i' as string]: 3 }}>
          <a href={primary.url} className="btn btn-green w-full sm:w-auto">
            {primary.label}
          </a>
          <a href={REPO} className="btn btn-light w-full sm:w-auto">
            View on GitHub
          </a>
          <a href="#download" className="inline-flex items-center justify-center px-1 py-2 text-[0.95rem] text-ink-2 underline underline-offset-4 hover:text-ios">
            Other systems
          </a>
        </div>
        <Proof release={release} />
        <div className="rise mt-6 max-w-xl" style={{ ['--i' as string]: 4 }}>
          <p className="label text-ink-2">Or with {install.label}</p>
          <CopyBlock text={install.text} />
        </div>
        <p className="label rise mt-5 text-ink-2" style={{ ['--i' as string]: 5 }}>
          macOS 12+ · Windows 10 and 11 · Linux (experimental) · iPhone view only on macOS
        </p>
      </div>

      <figure className="rise min-w-0 rounded-xl border border-line bg-paper-2 px-6 pt-8" style={{ ['--i' as string]: 3 }}>
        <img
          src="/shared/mirroring.png"
          alt="Handset mirroring an Android phone inside a device frame, with its toolbar beside it"
          width={880}
          height={1550}
          className="mx-auto h-[min(34rem,60svh)] w-auto max-w-full"
        />
      </figure>
    </section>
  )
}

const nf = (n: number) => n.toLocaleString('en-US')

/** Facts that show the project is alive: the release, when it came out, how often it is downloaded, its stars. */
function Proof({ release }: { release: Release | null }) {
  if (!release) return null
  const date = release.date ? new Date(release.date).toLocaleDateString('en-US', { year: 'numeric', month: 'short', day: 'numeric' }) : null
  const items: [string, string][] = [
    ['Latest', `v${release.version}${date ? `, ${date}` : ''}`],
    ...(release.downloads.total > 0 ? [['Downloads', nf(release.downloads.total)] as [string, string]] : []),
    ...(release.stars ? [['GitHub stars', nf(release.stars)] as [string, string]] : []),
    ['Licence', 'Apache-2.0'],
  ]
  return (
    <dl className="rise mt-8 grid max-w-xl grid-cols-2 gap-x-8 gap-y-4 border-t border-line pt-5 sm:grid-cols-4" style={{ ['--i' as string]: 3 }}>
      {items.map(([k, v]) => (
        <div key={k}>
          <dt className="label text-ink-2">{k}</dt>
          <dd className="font-medium tabular-nums">{v}</dd>
        </div>
      ))}
    </dl>
  )
}

function primaryDownload(release: Release | null, os: Os): { label: string; url: string } {
  const fall = release?.page ?? RELEASES
  const v = release ? ` v${release.version}` : ''
  if (os === 'windows') return { label: `Download for Windows${v}`, url: release?.windows?.url ?? fall }
  if (os === 'mac') return { label: `Download for macOS${v}`, url: release?.mac?.url ?? fall }
  return { label: 'Get it for Linux (experimental)', url: '#download' }
}
