const img = (name: string) => `/shared/${name}`

export function Connect() {
  const shots = [
    { src: 'connect-home.png', title: 'Cable', text: 'Plug in and the steps update as you go. The logo looks around while it waits.' },
    { src: 'connect-wifi.png', title: 'Wi-Fi', text: 'Phones that are paired on your network show up to tap, or type an address.' },
    { src: 'connect-qr.png', title: 'QR code', text: 'Scan a code with the phone to pair over Wi-Fi, no cable at all.' },
  ]
  return (
    <section className="section-y bg-paper-2">
      <div className="wrap">
        <div className="max-w-2xl">
          <h2 className="display h2">
            Connect any way <span className="fade">you like</span>
          </h2>
          <p className="mt-4 text-ink-2">
            With no phone connected, Handset opens on a connect screen inside the frame. It also shows an iPhone or iPad
            on macOS, with sound. That one is view only for now.
          </p>
        </div>
        <div className="-mx-5 mt-8 flex snap-x snap-mandatory gap-5 overflow-x-auto px-5 pb-2 sm:mx-0 sm:grid sm:grid-cols-3 sm:gap-6 sm:overflow-visible sm:px-0">
          {shots.map((s) => (
            <figure key={s.src} className="w-[11.5rem] shrink-0 snap-center sm:w-auto sm:max-w-none">
              <img src={img(s.src)} alt={`The ${s.title} connect screen`} width={529} height={1000} loading="lazy" className="mx-auto w-full max-w-[11rem]" />
              <figcaption className="mt-4 text-center">
                <span className="label inline-block rounded-lg bg-card px-3 py-1">{s.title}</span>
                <span className="mx-auto mt-3 block max-w-[16rem] text-[0.95rem] text-ink-2">{s.text}</span>
              </figcaption>
            </figure>
          ))}
        </div>
      </div>
    </section>
  )
}
