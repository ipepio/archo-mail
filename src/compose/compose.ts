/** Lógica pura del redactor: qué se puede enviar. */
import type { FileInfo } from '../api.ts'
import { checkEmail, cleanEmail } from '../flow.ts'

export const TO_EMPTY = 'Escribe a quién lo envías.'
export const TO_MANY = 'Solo se puede escribir una dirección.'
export const BODY_EMPTY = 'Escribe el mensaje o adjunta un archivo.'
export const SENDING = 'Enviando…'

export interface DraftFields {
  to: string
  subject: string
  text: string
  files: FileInfo[]
}

export type SendCheck =
  | { kind: 'error'; message: string }
  | { kind: 'confirm-subject' }
  | { kind: 'ready'; to: string; subject: string }

/** Una dirección por destinatario: esta versión no reparte en varios. */
export function recipients(value: string): string[] {
  return value.split(/[,;\s]+/).filter((part) => part !== '')
}

export function tooManyRecipients(value: string): boolean {
  return recipients(value).length > 1
}

export function checkSend(draft: DraftFields, confirmedSubject: boolean): SendCheck {
  const to = cleanEmail(draft.to)
  if (to === '') return { kind: 'error', message: TO_EMPTY }
  if (tooManyRecipients(to)) return { kind: 'error', message: TO_MANY }
  const problem = checkEmail(to)
  if (problem !== null) return { kind: 'error', message: problem }
  const body = draft.text.trim() !== '' || draft.files.length > 0
  if (!body) return { kind: 'error', message: BODY_EMPTY }
  const subject = cleanEmail(draft.subject)
  if (subject === '' && !confirmedSubject) return { kind: 'confirm-subject' }
  return { kind: 'ready', to, subject }
}
