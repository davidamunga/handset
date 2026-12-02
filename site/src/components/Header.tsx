import { Link } from '@tanstack/react-router'
import { useEffect, useRef } from 'react'
import { Mark } from './Mark'
import { RELEASES, REPO } from '../links'
import { useReleaseInfo } from '../release'

const nav = 'hidden whitespace-nowrap rounded-lg px-3.5 py-2 text-[0.95rem] text-ink-2 hover:bg-paper-2 hover:text-ink lg:block'
const item = 'block rounded-lg px-3 py-3 text-base text-ink hover:bg-paper-2'

export function Header() {
  const { release } = useReleaseInfo()
  const menu = useRef<HTMLDetailsElement>(null)
  const close = () => menu.current?.removeAttribute('open')
  // Escape closes the menu, and so does a tap outside it
  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === 'Escape' && close()
    const away = (e: PointerEvent) => menu.current && !menu.current.contains(e.target as Node) && close()
    window.addEventListener('keydown', key)
    window.addEventListener('pointerdown', away)
    return () => {
      window.removeEventListener('keydown', key)
      window.removeEventListener('pointerdown', away)
    }
  }, [])
  return (
    <header className="wrap relative flex items-center justify-between py-4">
      <Link to="/" className="display flex items-center gap-2.5 text-xl">
        <Mark className="size-9" />
        Handset
      </Link>
      <nav aria-label="Main" className="flex items-center gap-1">
        <Link to="/" hash="features" className={nav}>
          What it does
        </Link>
        <Link to="/" hash="download" className={nav}>
          Download
        </Link>
        <Link to="/agents" className={nav}>
          AI agents
        </Link>
        <Link to="/changelog" className={nav}>
          Changelog
        </Link>
        <Link to="/faq" className={nav}>
          FAQ
        </Link>
        <a className={nav} href={REPO}>
          GitHub
        </a>
        <a href={release?.page ?? RELEASES} className="btn ml-2 shrink-0 whitespace-nowrap !px-3.5 !py-2 text-[0.9rem]">
          {release ? `v${release.version}` : 'Releases'}
        </a>
        {/* below md the links live in a menu */}
        <details ref={menu} className="group lg:hidden">
          <summary
            className="btn btn-light grid size-11 cursor-pointer list-none place-items-center !p-0 [&::-webkit-details-marker]:hidden"
            aria-label="Menu"
          >
            <span className="grid gap-1.5" aria-hidden="true">
              <span className="block h-0.5 w-5 bg-ink transition-transform group-open:translate-y-2 group-open:rotate-45" />
              <span className="block h-0.5 w-5 bg-ink transition-opacity group-open:opacity-0" />
              <span className="block h-0.5 w-5 bg-ink transition-transform group-open:-translate-y-2 group-open:-rotate-45" />
            </span>
          </summary>
          <div className="absolute inset-x-5 top-full z-40 rounded-xl border border-line bg-card p-2 sm:inset-x-8">
            <Link to="/" hash="features" className={item} onClick={close}>
              What it does
            </Link>
            <Link to="/" hash="download" className={item} onClick={close}>
              Download
            </Link>
            <Link to="/agents" className={item} onClick={close}>
              AI agents
            </Link>
            <Link to="/changelog" className={item} onClick={close}>
              Changelog
            </Link>
            <Link to="/faq" className={item} onClick={close}>
              FAQ
            </Link>
            <a className={item} href={REPO}>
              GitHub
            </a>
          </div>
        </details>
      </nav>
    </header>
  )
}
