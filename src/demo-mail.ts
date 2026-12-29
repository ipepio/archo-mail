/** Buzones ficticios para ver Correo sin cuenta ni red. */
import type { Body, FileInfo, Folders, Letter, MailApi, Mark, Page, Query, ServerFolder, Trouble } from './api.ts'
import { searchLetters } from './mail/mailbox.ts'

/** Latencia simulada de la red: entre 150 y 500 ms. */
const wait = (): Promise<void> =>
  new Promise((resolve) => setTimeout(resolve, 150 + Math.floor(Math.random() * 351)))

interface SeedAttachment {
  name: string
  size: number
}

interface Seed {
  id: string
  name: string
  address: string
  to?: string
  replyTo?: string
  subject: string
  date: number
  preview: string
  unread?: boolean
  starred?: boolean
  body?: string
  attachments?: SeedAttachment[]
  fail?: Trouble
}

interface DemoBox {
  folders: ServerFolder[]
  /** Mensajes por carpeta, del más nuevo al más antiguo. */
  letters: Record<string, Letter[]>
  bodies: Record<string, Body>
  failures: Record<string, Trouble>
}

let nextReceived = 0
let nextDraft = 0
/** Fichas recibidas (tokens «r») y de borrador (tokens «c»), como en Rust. */
const received = new Map<string, FileInfo>()
const drafts = new Map<string, FileInfo>()

function receivedToken(): string {
  nextReceived += 1
  return `r${nextReceived}`
}

function draftToken(): string {
  nextDraft += 1
  return `c${nextDraft}`
}

const FOLDERS: ServerFolder[] = [
  { path: 'INBOX', name: 'INBOX', kind: 'inbox' },
  { path: '[Demo]/Todos', name: '[Demo] / Todos', kind: 'all' },
  { path: '[Demo]/Enviados', name: '[Demo] / Enviados', kind: 'sent' },
  { path: '[Demo]/Spam', name: '[Demo] / Spam', kind: 'spam' },
  { path: '[Demo]/Papelera', name: '[Demo] / Papelera', kind: 'trash' },
  { path: 'Casa/Facturación', name: 'Casa / Facturación', kind: 'other' },
  { path: 'Trabajo', name: 'Trabajo', kind: 'other' },
]

/** Correo antiguo para recorrer varias páginas. */
function olderSeeds(prefix: string, count: number, now: number): Seed[] {
  const people = ['Nuria Salas', 'Óscar Peña', 'Taller del barrio', 'Biblioteca', 'Clara Vidal']
  return Array.from({ length: count }, (_, index) => {
    const person = people[index % people.length] ?? 'Nuria Salas'
    const number = count - index
    return {
      id: `${prefix}-${number}`,
      name: person,
      address: `${person.split(' ')[0]?.toLowerCase()}@example.org`,
      subject: index % 37 === 5 ? `Acta de la reunión ${number}` : `Mensaje antiguo ${number}`,
      date: now - (520 + index) * 86_400,
      preview: `Contenido de ejemplo número ${number}.`,
      unread: index % 9 === 0,
      starred: index % 25 === 0,
    }
  })
}

function buildBox(seeds: Seed[], own: string, now: number): DemoBox {
  const letters: Record<string, Letter[]> = {}
  const bodies: Record<string, Body> = {}
  const failures: Record<string, Trouble> = {}
  const add = (path: string, seed: Seed): void => {
    ;(letters[path] ??= []).push({
      id: seed.id,
      name: seed.name,
      address: seed.address,
      toName: '',
      toAddress: seed.to ?? own,
      replyTo: seed.replyTo ?? '',
      subject: seed.subject,
      date: seed.date,
      preview: seed.preview,
      unread: seed.unread ?? false,
      starred: seed.starred ?? false,
    })
    if (seed.fail !== undefined) {
      failures[seed.id] = { ...seed.fail }
      return
    }
    const files = (seed.attachments ?? []).map((attachment): FileInfo => {
      const token = receivedToken()
      const info: FileInfo = { token, name: attachment.name, size: attachment.size }
      received.set(token, info)
      return info
    })
    bodies[seed.id] = { text: seed.body ?? seed.preview, files }
  }
  for (const seed of [...seeds, ...olderSeeds('ant', 164, now)]) add('INBOX', seed)
  for (const seed of [...seeds, ...olderSeeds('todo', 400, now)]) {
    add('[Demo]/Todos', { ...seed, id: `todos-${seed.id}` })
  }
  for (const [index, to] of ['marta.ruiz@example.org', 'pablo@example.org'].entries()) {
    add('[Demo]/Enviados', {
      id: `env-${index}`, name: 'Ana', address: own, to, subject: `Re: Comida ${index + 1}`,
      date: now - (index + 1) * 40_000, preview: 'Perfecto, allí nos vemos.',
    })
  }
  add('[Demo]/Spam', {
    id: 'spam-1', name: 'Premio seguro', address: 'premio@example.net', subject: 'Has ganado',
    date: now - 90_000, preview: 'Reclama ahora tu premio.', unread: true,
  })
  for (const seed of olderSeeds('fac', 8, now)) add('Casa/Facturación', seed)
  return { folders: FOLDERS, letters, bodies, failures }
}

function primarySeeds(now: number): Seed[] {
  const longBody = [
    'Hola:',
    'Estas son las notas completas de la reunión del barrio. Las copio aquí para que no se pierda nada y puedas responder con calma cuando tengas un rato.',
    'Primero hablamos del taller de los sábados. Hay sitio para doce personas y ya se han apuntado nueve, así que conviene confirmar la inscripción esta semana. Faltan dos mesas grandes y algunas sillas plegables; si alguien puede prestarlas hasta que termine el trimestre, mejor que mejor.',
    'Después repasamos el calendario de actividades: la feria de primavera será el segundo fin de semana, la exposición de fotografía se traslada a mayo y la salida a la sierra queda pendiente de que alguien se encargue del transporte.',
    'También se comentó el presupuesto. La partida de materiales crece un poco, pero se compensa con el menor gasto en impresiones porque este año casi todo se envía por correo. Dejo la tabla completa al final de este mensaje por si hace falta consultarla más tarde.',
    'Por último, recordad que la próxima reunión vuelve a ser en la sala pequeña a las siete y media. Si no puedes venir, responde a este mensaje antes del jueves para incluir tus propuestas en el orden del día.',
    'Gracias por la paciencia y hasta pronto.',
    'PalabraMuylargaSinEspaciosParaComprobarQueElTextoLargoSeParteBienAunqueNoHayaNingunPuntoDeCorteNaturalEnTodaLaLinea.',
  ].join('\n\n')

  const linkBody = [
    'He estado mirando rutas para el fin de semana y he encontrado varios enlaces que conviene abrir con calma:',
    'La ruta principal está en https://es.wikipedia.org/wiki/Sierra_(Madrid), con fotos y una descripción bastante completa.',
    'También hay una agenda de actividades en https://example.org/eventos?dia=viernes). Esa dirección termina con un paréntesis que sobra, pero dentro lleva la consulta completa.',
    'Y el aviso de la asociación está en (https://example.org/aviso). Si alguno no carga, avisad por aquí y lo miramos.',
    'Un saludo.',
  ].join('\n\n')

  return [
    {
      id: 'm-01',
      name: 'Marta Ruiz',
      address: 'marta.ruiz@example.org',
      replyTo: 'marta.responder@example.org',
      subject: 'Comida del viernes',
      date: now - 600,
      preview: '¿Te apetece quedar a las 14:00 cerca de la oficina?',
      unread: true,
      body: 'Hola:\n\n¿Te apetece quedar a las 14:00 cerca de la oficina? El jueves se me complica, pero el viernes lo tengo libre.\n\nUn saludo,\nMarta',
    },
    {
      id: 'm-02',
      name: 'María de los Ángeles Fernández de la Vega y del Olmo',
      address: 'maria.fernandez.delavega@example.org',
      subject: 'Propuesta para la revisión trimestral de presupuestos y calendario de entregas',
      date: now - 7200,
      preview: 'Adjunto las cifras actualizadas y el calendario propuesto para las próximas semanas.',
      unread: true,
      starred: true,
      body: 'Buenas:\n\nAdjunto las cifras actualizadas y el calendario propuesto para las próximas semanas. Si te parece bien, las revisamos el martes por la mañana y cerramos los cambios antes del viernes.\n\nGracias.',
    },
    {
      id: 'm-03',
      name: 'Soporte de ejemplo',
      address: 'soporte@example.org',
      subject: '',
      date: now - 86_400,
      preview: 'Tu solicitud se ha registrado y está pendiente de revisión.',
      body: 'Tu solicitud se ha registrado y está pendiente de revisión. Te responderemos en cuanto haya novedades.',
    },
    {
      id: 'm-04',
      name: 'Boletín de la comunidad',
      address: 'boletin@example.org',
      subject: 'Notas de la comunidad',
      date: now - 2 * 86_400,
      preview: 'Un resumen largo de lo que ha pasado este mes en el barrio y en el taller.',
      starred: true,
      body: longBody,
    },
    {
      id: 'm-05',
      name: 'Lucía Prats',
      address: 'lucia.prats@example.org',
      subject: 'Enlaces de la ruta',
      date: now - 5 * 86_400,
      preview: 'Mira https://es.wikipedia.org/wiki/Sierra_(Madrid), y también https://example.org/eventos?dia=viernes).',
      unread: true,
      body: linkBody,
    },
    {
      id: 'm-06',
      name: 'Gestoría Central',
      address: 'facturas@gestoria.example',
      subject: 'Facturas de diciembre',
      date: now - 10 * 86_400,
      preview: 'Van adjuntas la factura de diciembre y el resumen anual en dos archivos.',
      body: 'Hola:\n\nTe envío las facturas de diciembre y el resumen anual. Cualquier duda me escribes.\n\nUn saludo.',
      attachments: [
        { name: 'factura-diciembre.pdf', size: 48_213 },
        { name: 'resumen-anual.ods', size: 12_034 },
      ],
    },
    {
      id: 'm-07',
      name: 'Sistema de avisos',
      address: 'avisos@example.org',
      subject: 'Mensaje que no se puede abrir',
      date: now - 30 * 86_400,
      preview: 'Este mensaje falla al leerse en la demo.',
      fail: {
        message:
          'No se pudo leer el mensaje: el servidor no respondió a tiempo. Inténtalo otra vez.',
        signIn: false,
      },
    },
    {
      id: 'm-08',
      name: 'Equipo de Archo',
      address: 'equipo@archo.example',
      subject: 'Recordatorio de la reunión',
      date: now - 60 * 86_400,
      preview: 'Mañana a las 10:00 en la sala pequeña. Lleva el portátil.',
      starred: true,
      body: 'Mañana a las 10:00 en la sala pequeña. Lleva el portátil para probar la última versión.',
    },
    {
      id: 'm-09',
      name: 'Irene Costa',
      address: 'irene.costa@example.org',
      subject: 'Fotos del viaje',
      date: now - 120 * 86_400,
      preview: 'Te paso unas cuantas fotos cuando llegue a casa.',
      unread: true,
      body: 'Hola:\n\nTe paso unas cuantas fotos cuando llegue a casa. Creo que salieron bastante bien las de la tarde.\n\nHablamos pronto.',
    },
    {
      id: 'm-10',
      name: 'Avisos del ayuntamiento',
      address: 'ayuntamiento@example.org',
      subject: 'Corte de agua el jueves por la mañana',
      date: now - 200 * 86_400,
      preview: 'El suministro se interrumpirá entre las 9:00 y las 12:00.',
      body: 'El suministro se interrumpirá entre las 9:00 y las 12:00 del jueves para revisar la tubería principal.',
    },
    {
      id: 'm-11',
      name: 'Pablo Navarro',
      address: 'pablo.navarro@example.org',
      replyTo: 'pablo@example.org',
      subject: '¿Sigue en pie la exposición de fotografía?',
      date: now - 300 * 86_400,
      preview: 'Quería confirmar la fecha antes de pedir las copias.',
      body: 'Hola:\n\nQuería confirmar la fecha antes de pedir las copias. ¿Sigue en pie la exposición de fotografía para el segundo fin de semana?\n\nGracias.',
    },
    {
      id: 'm-12',
      name: 'Nodo de pruebas',
      address: 'nodo@example.org',
      subject: 'Asunto con una dirección muy larga https://example.org/documentos/2026/informe-final.pdf',
      date: now - 500 * 86_400,
      preview:
        'Una vista previa muy larga para comprobar que la fila corta con puntos suspensivos y no ensancha la lista aunque no haya ningún espacio durante bastante trecho.',
      body: 'Una vista previa muy larga para comprobar que la fila corta con puntos suspensivos y no ensancha la lista aunque no haya ningún espacio durante bastante trecho.\n\nTambién sirve para ver la fecha de un mensaje antiguo.',
    },
  ]
}

function generatedSeeds(email: string, now: number): Seed[] {
  const domain = email.split('@')[1] ?? 'example.org'
  const local = email.split('@')[0] ?? 'cuenta'
  const box = local.trim() === '' ? 'cuenta' : local.trim()
  return [
    {
      id: 'gen-01',
      name: 'Equipo de Archo',
      address: `equipo@${domain}`,
      subject: `Bienvenida a ${box}`,
      date: now - 300,
      preview: 'Esta es una bandeja de ejemplo generada para esta cuenta.',
      unread: true,
      body: `Hola ${box}:\n\nEsta es una bandeja de ejemplo generada para esta cuenta. Puedes leer, marcar y responder mensajes sin conexión.`,
    },
    {
      id: 'gen-02',
      name: 'Resumen semanal',
      address: `resumen@${domain}`,
      subject: 'Lo más leído de la semana',
      date: now - 3600,
      preview: 'Cinco lecturas cortas para la pausa de la mañana.',
      body: 'Cinco lecturas cortas para la pausa de la mañana.\n\n1. Una ruta por la sierra.\n2. Un recetario de temporada.\n3. Tres ideas para ordenar el taller.',
      unread: true,
    },
    {
      id: 'gen-03',
      name: 'Agenda local',
      address: `agenda@${domain}`,
      subject: 'Enlaces de interés',
      date: now - 86_400,
      preview: 'Recuerda revisar https://example.org/agenda, y el aviso de (https://example.org/aviso).',
      body: 'Recuerda revisar https://example.org/agenda, y el aviso de (https://example.org/aviso). Hay cambios de horario esta semana.',
    },
    {
      id: 'gen-04',
      name: 'Administración',
      address: `admin@${domain}`,
      subject: 'Documento adjunto',
      date: now - 3 * 86_400,
      preview: 'Te dejamos el justificante en un archivo adjunto.',
      body: 'Te dejamos el justificante en un archivo adjunto.',
      attachments: [{ name: 'justificante.pdf', size: 92_340 }],
    },
    {
      id: 'gen-05',
      name: 'Recordatorios',
      address: `avisos@${domain}`,
      subject: '',
      date: now - 8 * 86_400,
      preview: 'Mañana toca revisar la configuración de la cuenta.',
      starred: true,
      body: 'Mañana toca revisar la configuración de la cuenta. No hace falta hacer nada más por ahora.',
    },
    {
      id: 'gen-06',
      name: 'Conversación antigua',
      address: `archivo@${domain}`,
      subject: 'Mensaje guardado del mes pasado',
      date: now - 35 * 86_400,
      preview: 'Un mensaje antiguo para comprobar cómo se muestran las fechas.',
      body: 'Un mensaje antiguo para comprobar cómo se muestran las fechas en la lista.',
    },
  ]
}

const boxes = new Map<string, DemoBox>()

function boxFor(email: string): DemoBox {
  const key = email.trim().toLowerCase()
  const existing = boxes.get(key)
  if (existing !== undefined) return existing
  const now = Math.floor(Date.now() / 1000)
  const box =
    key === 'ana@example.org'
      ? buildBox(primarySeeds(now), key, now)
      : buildBox(generatedSeeds(key, now), key, now)
  boxes.set(key, box)
  return box
}

const PAGE = 50

function demoPage(box: DemoBox, query: Query): Page {
  const found = searchLetters(box.letters[query.mailbox] ?? [], query.text ?? '')
    .filter((letter) => (!query.unread || letter.unread) && (!query.starred || letter.starred))
    .sort((a, b) => b.date - a.date)
  // Aquí la posición es la fecha del último entregado.
  const after = query.after === undefined ? Infinity : Number(query.after)
  const rest = found.filter((letter) => letter.date < after)
  const letters = rest.slice(0, PAGE)
  const last = letters.at(-1)?.date ?? 0
  const again = query.again === undefined ? last : Number(query.again)
  const kept = found.filter((letter) => letter.date < last && letter.date >= again)
  const end = kept.at(-1)?.date ?? last
  return {
    letters: letters.map((letter) => ({ ...letter })),
    kept: kept.map(({ id, unread, starred }) => ({ id, unread, starred })),
    total: found.length,
    position: last === 0 ? null : String(end),
    more: found.some((letter) => letter.date < end),
  }
}

function missingLetter(): Trouble {
  return {
    message: 'El mensaje ya no está en la bandeja. Actualiza para ver los mensajes recientes.',
    signIn: false,
  }
}

export const demoMail: MailApi = {
  async folders(email: string): Promise<Folders> {
    await wait()
    const box = boxFor(email)
    return {
      list: box.folders.map((folder) => ({ ...folder })),
      unread: (box.letters.INBOX ?? []).filter((letter) => letter.unread).length,
    }
  },

  async page(email: string, query: Query): Promise<Page> {
    await wait()
    return demoPage(boxFor(email), query)
  },

  async read(email: string, id: string): Promise<Body> {
    await wait()
    const box = boxFor(email)
    const failure = box.failures[id]
    if (failure !== undefined) throw { ...failure }
    const body = box.bodies[id]
    if (body === undefined) throw missingLetter()
    return {
      text: body.text,
      files: body.files.map((file) => ({ ...file })),
    }
  },

  async mark(email: string, id: string, change: Mark): Promise<void> {
    await wait()
    const box = boxFor(email)
    const letter = Object.values(box.letters).flat().find((item) => item.id === id)
    if (letter === undefined) throw missingLetter()
    if ('unread' in change) letter.unread = change.unread
    else letter.starred = change.starred
  },

  async send(email: string, message): Promise<void> {
    await wait()
    void email
    const to = message.to.trim().toLowerCase()
    if (to === 'fallo@example.org') {
      const trouble: Trouble = {
        message:
          'No se pudo enviar el mensaje: el servidor del destinatario lo rechazó. El borrador se conserva para reintentarlo.',
        signIn: false,
      }
      throw trouble
    }
    if (to === 'sesion@example.org') {
      const trouble: Trouble = {
        message:
          'La sesión ha caducado. Vuelve a entrar para enviar el mensaje; el borrador se conserva.',
        signIn: true,
      }
      throw trouble
    }
  },

  async pickFiles(held: string[]): Promise<FileInfo[]> {
    await wait()
    const count = held.length
    const firstToken = draftToken()
    const secondToken = draftToken()
    const files: FileInfo[] = [
      {
        token: firstToken,
        name: `adjunto-${firstToken.slice(1)}-${count + 1}.pdf`,
        size: 48_213,
      },
      {
        token: secondToken,
        name: `imagen-${secondToken.slice(1)}.png`,
        size: 128_734,
      },
    ]
    for (const file of files) drafts.set(file.token, file)
    return files.map((file) => ({ ...file }))
  },

  async keepFiles(tokens: string[]): Promise<FileInfo[]> {
    await wait()
    const copies: FileInfo[] = []
    for (const token of tokens) {
      const source = received.get(token)
      const newToken = draftToken()
      const copy: FileInfo = {
        token: newToken,
        name: source?.name ?? `adjunto-${token}.txt`,
        size: source?.size ?? 1_024,
      }
      drafts.set(newToken, copy)
      copies.push({ ...copy })
    }
    return copies
  },

  async dropFiles(tokens: string[]): Promise<void> {
    await wait()
    for (const token of tokens) {
      if (token.startsWith('c')) drafts.delete(token)
    }
  },

  async saveFile(token: string): Promise<boolean> {
    await wait()
    void token
    return true
  },

  async openLink(url: string): Promise<void> {
    await wait()
    void url
  },

  async setUnsaved(unsaved: boolean): Promise<void> {
    await wait()
    void unsaved
  },
}
