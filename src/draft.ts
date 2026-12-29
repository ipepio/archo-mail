/** Borradores: viven en memoria, ligados a la cuenta desde la que se abrieron. */
import type { Body, FileInfo, Letter, Trouble } from './api.ts'
import { correspondent } from './mail/mailbox.ts'

export interface Draft {
  key: string
  /** Cuenta remitente. No cambia al navegar por otras bandejas. */
  from: string
  to: string
  subject: string
  text: string
  files: FileInfo[]
  inReplyTo: string | null
  /** Estado del envío: es del borrador, no de la ventana que lo muestra. */
  sending: boolean
  problem: Trouble | null
}

let next = 0

export function newDraft(from: string, fields: Partial<Omit<Draft, 'key' | 'from'>> = {}): Draft {
  return {
    key: `d${++next}`, from, to: '', subject: '', text: '', files: [], inReplyTo: null,
    sending: false, problem: null, ...fields,
  }
}

function prefixed(prefix: string, subject: string): string {
  return subject.toLowerCase().startsWith(prefix.toLowerCase()) ? subject : `${prefix}${subject}`
}

function quote(text: string): string {
  return text.trimEnd().split('\n').map((line) => (line.startsWith('>') ? `>${line}` : `> ${line}`)).join('\n')
}

export function replyDraft(from: string, letter: Letter, body: Body): Draft {
  const when = new Date(letter.date * 1000).toLocaleString('es', { dateStyle: 'long', timeStyle: 'short' })
  // Contestar a un mensaje propio sigue la conversación con quien lo recibió.
  const other = correspondent(letter, from)
  return newDraft(from, {
    to: other.outgoing ? other.address : letter.replyTo || letter.address,
    subject: prefixed('Re: ', letter.subject),
    text: `\n\nEl ${when}, ${letter.name || letter.address} escribió:\n${quote(body.text)}\n`,
    inReplyTo: letter.id,
  })
}

/** `files` deben ser copias propias del borrador (`api.keepFiles`). */
export function forwardDraft(from: string, letter: Letter, body: Body, files: FileInfo[]): Draft {
  return newDraft(from, {
    subject: prefixed('Fwd: ', letter.subject),
    text: `\n\n—— Mensaje reenviado ——\nDe: ${letter.address}\nAsunto: ${letter.subject}\n\n${body.text}`,
    files,
  })
}

/** Un borrador recién abierto y vacío se puede cerrar sin guardar nada. */
export function isEmpty(draft: Draft): boolean {
  return [draft.to, draft.subject, draft.text].every((value) => value.trim() === '') && draft.files.length === 0
}
