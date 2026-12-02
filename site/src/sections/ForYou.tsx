const yes = [
  'You demo an Android app and want screenshots and recordings that look finished.',
  'You would rather use a real keyboard and mouse than poke at a small screen.',
  'You show your phone in a call, a talk or a stream.',
  'You want a teammate to watch your phone by link, with nothing to install on their side.',
]
const no = [
  'You need full control of an iPhone or iPad. On macOS they are view only for now.',
  'You want to share your phone over the internet. Share works on your own network for now.',
  'You want a farm of cloud devices. Handset mirrors the phone you are holding.',
]

/** Who it is for, and who it is not: two plain lists. */
export function ForYou() {
  return (
    <section className="wrap section-y grid grid-cols-1 gap-8 lg:grid-cols-12 lg:gap-14">
      <h2 className="display h2 lg:col-span-4">Who it is for</h2>
      <div className="grid min-w-0 gap-6 lg:col-span-8 xl:grid-cols-2">
        <List title="A good fit if" items={yes} mark="+" />
        <List title="Probably not, if" items={no} mark="–" />
      </div>
    </section>
  )
}

function List({ title, items, mark }: { title: string; items: string[]; mark: string }) {
  return (
    <div className="card p-6 sm:p-7">
      <h3 className="display text-lg">{title}</h3>
      <ul className="mt-4 space-y-3 text-ink-2">
        {items.map((t) => (
          <li key={t} className="flex gap-3">
            <span className="mt-0.5 w-4 shrink-0 font-mono text-sm text-ink" aria-hidden="true">
              {mark}
            </span>
            {t}
          </li>
        ))}
      </ul>
    </div>
  )
}
