const items = [
  { title: 'Use it', text: 'Click, type and scroll on the mirrored phone. Cable or Wi-Fi.', href: '#features' },
  { title: 'Capture it', text: 'Screenshots and recordings in 23 real device frames, styled your way.', href: '#style' },
  { title: 'Share it', text: 'Show your phone to anyone on your network with a link.', href: '#share' },
  { title: 'Automate it', text: 'An MCP server, so AI agents can read and tap the screen.', href: '#agents' },
]

/** The four things Handset does, one line each, each linking to its row below. */
export function Strip() {
  return (
    <section aria-label="What Handset does" className="border-y border-line bg-paper-2">
      <ul className="wrap grid grid-cols-2 gap-x-5 lg:grid-cols-4">
        {items.map((i) => (
          <li key={i.title}>
            <a href={i.href} className="block h-full py-4 sm:py-5 lg:pr-6 hover:text-ios">
              <span className="display block text-base">{i.title}</span>
              <span className="mt-1 block text-[0.875rem] leading-snug text-ink-2">{i.text}</span>
            </a>
          </li>
        ))}
      </ul>
    </section>
  )
}
