import { AUTHOR, REPO } from '../links'

export function About() {
  return (
    <section id="about" className="wrap section-y">
      <div className="grid gap-10 lg:grid-cols-12">
        <h2 className="display h2 lg:col-span-5">
          Open source, built on scrcpy
        </h2>
        <div className="space-y-5 text-ink-2 lg:col-span-7">
          <p>
            Handset is made by{' '}
            <a className="font-medium text-ink underline underline-offset-4" href={AUTHOR.url}>
              {AUTHOR.name}
            </a>{' '}
            (
            <a className="font-medium text-ink underline underline-offset-4" href={AUTHOR.social}>
              {AUTHOR.handle}
            </a>
            ) and is licensed under{' '}
            <a className="font-medium text-ink underline underline-offset-4" href={`${REPO}/blob/main/LICENSE`}>
              Apache-2.0
            </a>
            . Read the code, report a problem, or send a fix on{' '}
            <a className="font-medium text-ink underline underline-offset-4" href={REPO}>
              GitHub
            </a>
            .
          </p>
          <p>
            It speaks the{' '}
            <a className="font-medium text-ink underline underline-offset-4" href="https://github.com/Genymobile/scrcpy">
              scrcpy
            </a>{' '}
            protocol and embeds the unmodified scrcpy server by Genymobile and Romain Vimont, also Apache-2.0, to read the
            phone. Handset is an independent app. It is not affiliated with or endorsed by Genymobile.
          </p>
          <p>
            The page is set in{' '}
            <a className="font-medium text-ink underline underline-offset-4" href="https://rsms.me/inter/">
              Inter
            </a>{' '}
            by Rasmus Andersson and the Inter Project Authors, and code in{' '}
            <a className="font-medium text-ink underline underline-offset-4" href="https://github.com/evilmartians/mono">
              Martian Mono
            </a>{' '}
            by the Martian Mono Project Authors. Both are free under the SIL Open Font License 1.1;{' '}
            <a className="font-medium text-ink underline underline-offset-4" href="/fonts/Inter-OFL.txt">
              Inter&apos;s licence
            </a>{' '}
            is here.
          </p>
        </div>
      </div>
    </section>
  )
}
