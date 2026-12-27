// Hexcomb beside Claude: after Claude has changed files, a quiet line above the prompt offers a review. In the desktop app, Hexcomb
// opens in the Terminal panel next to the chat, and in a terminal it takes the whole screen until you quit it. Comments you write
// there go back to Claude when you say so. Everything Hexcomb knows comes from `hexcomb --status`, which only reads.
import { atom, read, update } from 'claude-code'
import type { EngineInterface, Register } from 'claude-code'

import type { Status } from '../types'

const COMMAND = 'hexcomb'
const INSTALL = [
  'Hexcomb isn’t installed on this computer, or it is older than 0.8.2. It is free and open source.',
  'macOS and Linux: curl -fsSL https://16xlabs.com/hexcomb | sh',
  'Windows, in PowerShell: irm https://16xlabs.com/hexcomb.ps1 | iex',
].join('\n')
// The tools of the desktop app that open its Terminal panel and put it beside the chat.
const RUN = 'mcp__terminal__run_in_terminal'
const TABS = 'mcp__terminal__list_terminal_tabs'
const SHOW = 'mcp__ccd_view__show_pane'

const status = atom({ plugin: 'hexcomb', key: 'status' } as const, null, { shape: 'status-1' })
const isOffered = atom({ plugin: 'hexcomb', key: 'isOffered' } as const, false)
const drafted = atom({ plugin: 'hexcomb', key: 'drafted' } as const, [])
const tab = atom({ plugin: 'hexcomb', key: 'tab' } as const, null)

const plural = (n: number, what: string) => `${n.toLocaleString('en-US')} ${what}${n === 1 ? '' : 's'}`
// Every text for Claude starts with this line, so a prompt that holds one can be told from others.
const firstLine = (text: string) => text.split('\n', 1)[0] ?? text

/** What stands about each comment. If that can't be told apart, the whole text stands for every one of them. */
function parts(now: Status): { id: number; text: string }[] {
  const starts: number[] = []
  for (const i of now.comments.keys()) {
    // The number, the file and the line, and then the code between its marks. A comment can hold a list, too.
    const head = new RegExp(`\\n\\n${i + 1}\\. [^\\n]+\\n\\n\`{3,}\\n`, 'g')
    head.lastIndex = starts.at(-1) ?? 0
    const at = head.exec(now.text)?.index
    if (at === undefined) return now.comments.map(id => ({ id, text: now.text }))
    starts.push(at)
  }
  return now.comments.map((id, i) => ({ id, text: now.text.slice(starts[i], starts[i + 1]).trim() }))
}
/** The same words in one line and without their number, because one more comment moves the others. */
const plain = (text: string) => text.trim().replace(/^\d+\. /, '').replace(/\s+/g, ' ')
/** The comments that a prompt holds, because this plugin put them there or the user pasted them. */
async function within($: EngineInterface, prompt: string, now: Status | null): Promise<number[]> {
  if (!now?.text || !prompt.includes(firstLine(now.text))) return []
  const ours = await read($, drafted)
  const all = plain(prompt)
  return parts(now).flatMap(one => (ours.includes(one.id) || all.includes(plain(one.text)) ? [one.id] : []))
}

/** What a tool of the app answered, as plain text. */
const words = (ran: { text?: string; result?: unknown; deny?: string } | undefined) =>
  ran?.text ?? JSON.stringify(ran?.result ?? '').replaceAll('\\"', '"')

// Hexcomb believes a session for this long, so one that crashed doesn't seem to work for ever. Until then it says it again.
const MINUTES = 10
const WHY = {
  'permission prompt': 'it asks for permission',
  'sandbox request': 'it asks for permission',
  'worker request': 'it asks for permission',
  'input needed': 'it has a question',
  'dialog open': '',
  'goal proposal': 'it proposes a goal',
} as const

let program: string | undefined
let watch: { cancel: () => void } | undefined
/** What the changes were when the user or Claude last knew them. */
let before: string | undefined

// ---- Asking Hexcomb ------------------------------------------------------------------------------------------------------
async function ask($: EngineInterface, name: string): Promise<Status | undefined> {
  const folder = await $.session.root()
  const ran = await $.process.run([name, '--status', folder], { timeoutMs: 120_000 }).catch(() => undefined)
  if (ran?.exitCode !== 0) return undefined
  try {
    const said = JSON.parse(ran.stdout) as Status
    return said.version === 1 ? said : undefined
  } catch {
    return undefined
  }
}
/** Finds Hexcomb where its installer puts it, because an app doesn't always know the terminal's PATH. */
async function find($: EngineInterface): Promise<string | undefined> {
  if (program) return program
  const home = await $.env.get('HOME')
  const local = await $.env.get('LOCALAPPDATA')
  const all = ['hexcomb', home && `${home}/.local/bin/hexcomb`, local && `${local}\\Programs\\Hexcomb\\hexcomb.exe`]
  for (const name of all) {
    if (!name) continue
    const ran = await $.process.run([name, '--help'], { timeoutMs: 10_000 }).catch(() => undefined)
    if (ran?.exitCode === 0 && ran.stdout.includes('--status')) return (program = name)
  }
  return undefined
}
async function look($: EngineInterface): Promise<Status | null> {
  const name = await find($)
  const now = (name && (await ask($, name))) || null
  await update($, status, () => now)
  return now
}

// ---- Saying what Claude does ---------------------------------------------------------------------------------------------
let beat: { cancel: () => void } | undefined
let said: Promise<void> = Promise.resolve()
/** Tells Hexcomb what this session does, for its Review window. One after the other, so the last word is the newest. */
function tell($: EngineInterface, session: string, state: 'working' | 'waiting' | 'done' | 'gone', why = ''): Promise<void> {
  said = said.then(async () => {
    const name = await find($)
    if (!name) return
    const long = state === 'working' || state === 'waiting' ? ['--for', String(MINUTES)] : []
    const more = why ? ['--why', why] : []
    const argv = [name, '--agent', state, '--from', 'Claude', '--session', session, ...long, ...more, await $.session.root()]
    await $.process.run(argv, { timeoutMs: 10_000 }).catch(() => undefined)
  })
  return said
}

// ---- Opening it ----------------------------------------------------------------------------------------------------------
/** Whether Hexcomb still runs in the tab that was opened for it. */
async function isOpen($: EngineInterface): Promise<string | null> {
  const id = await read($, tab)
  if (!id) return null
  const said = await $.tool.call({ tool: TABS }).catch(() => undefined)
  // The list names each tab with what runs in it. One that is back at its prompt has no Hexcomb any more.
  const here = words(said).split('{').find(part => part.includes(`"${id}"`))
  const runs = here !== undefined && !/"is_running_command"\s*:\s*false/.test(here)
  if (!runs) await update($, tab, () => null)
  return runs ? id : null
}
async function openBeside($: EngineInterface, name: string, consent: string): Promise<string | undefined> {
  const open = await isOpen($)
  if (open) {
    await $.tool.call({ tool: SHOW, pane: 'terminal', tab_id: open, consent }).catch(() => undefined)
    return undefined
  }
  const folder = await $.session.root()
  const isWindows = /^[a-z]:\\/i.test(folder)
  const quoted = isWindows ? `& '${name.replaceAll("'", "''")}'` : `'${name.replaceAll("'", `'\\''`)}'`
  // The panel takes plain characters only. Its own shell knows Hexcomb by its short name.
  const command = `${/^[\x20-\x7e]*$/.test(name) && name !== 'hexcomb' ? quoted : 'hexcomb'} --review --from Claude`
  const ran = await $.tool.call({ tool: RUN, command, cwd: folder, title: 'Hexcomb', consent }).catch(no => ({ deny: String(no) }))
  const id = /"tab_id"\s*:\s*"([^"]+)"/.exec(words(ran))?.[1]
  if (!id) return `Hexcomb couldn’t be opened from here. In a terminal, this does the same: ${command}`
  await update($, tab, () => id)
  await $.tool.call({ tool: SHOW, pane: 'terminal', tab_id: id, consent }).catch(() => undefined)
  follow($)
  return undefined
}
async function openHere($: EngineInterface, name: string): Promise<string | undefined> {
  const cwd = await $.session.root()
  const failed = await $.process.run([name, '--review', '--from', 'Claude'], { terminal: true, cwd }).then(
    () => false,
    () => true,
  )
  if (failed) return 'This terminal can’t show Hexcomb here. In another tab, this does the same: hexcomb --review'
  const now = await look($)
  if (!now?.text) return undefined
  // What is typed already stays, and comments that are there already don't come twice.
  const { text } = await $.prompt.read()
  const there = await within($, text, now)
  const missing = parts(now).filter(one => !there.includes(one.id))
  if (missing.length === 0) return undefined
  const more = there.length === 0 ? now.text : [firstLine(now.text), ...missing.map(one => one.text)].join('\n\n')
  const { isFilled } = await $.prompt.fill({ text: text ? `\n\n${more}` : more, mode: 'append' })
  if (isFilled) await update($, drafted, () => [...now.comments])
  return undefined
}
/** Opens Hexcomb on what changed. Returns what went wrong, if something did. */
async function review($: EngineInterface, consent: string): Promise<string | undefined> {
  const name = await find($)
  if (!name) return INSTALL
  await update($, isOffered, () => false)
  const surfaces = await $.session.surfaces()
  return surfaces.includes('terminal') ? openHere($, name) : openBeside($, name, consent)
}

// ---- What comes back -----------------------------------------------------------------------------------------------------
/** While Hexcomb is open beside the chat, comments show up here as they are written. Looking at one file's time costs nothing. */
function follow($: EngineInterface) {
  watch?.cancel()
  let seen = 0
  let quiet = 0
  watch = $.clock.every(2000, () => {
    void (async () => {
      const notes = (await read($, status))?.notes
      const time = notes ? ((await $.fs.stat(notes).catch(() => undefined))?.mtimeMs ?? 0) : 0
      quiet += 1
      // An hour without a mark or a comment: nobody is reviewing any more. The next turn looks again.
      if (quiet > 1800) return watch?.cancel()
      if (time === seen) return
      const isFirst = seen === 0
      ;[seen, quiet] = [time, 0]
      if (!isFirst) await look($)
    })()
  })
}
async function markSent($: EngineInterface, ids: readonly number[]) {
  const name = await find($)
  if (!name || ids.length === 0) return
  const ran = await $.process.run([name, '--sent', ids.join(','), await $.session.root()]).catch(() => undefined)
  if (ran?.exitCode !== 0) $.ui.toast('Claude has your comments, but Hexcomb couldn’t remember that. It may offer them again.')
  await look($)
}
async function send($: EngineInterface) {
  const now = await look($)
  if (!now?.text) return
  // These are the user's own words, and they pressed the button to say them.
  const consent = 'Pressed “Send to Claude” for the comments they wrote in Hexcomb'
  const done = await $.prompt.submit({ text: now.text, asUser: true, consent })
  // The hook below doesn't hear what this plugin submits itself.
  if (!('drop' in done)) await markSent($, now.comments)
}

// ---- When ------------------------------------------------------------------------------------------------------------------
export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    await $.command.register({ name: COMMAND, description: 'Review what changed, in Hexcomb' })
    // What was there before Claude began is no news.
    void look($).then(now => {
      before ??= now?.print
    })
    return next(e)
  })

  on('command.run', { command: COMMAND }, async $ => {
    const trouble = await review($, 'Typed /hexcomb')
    return trouble ? { text: trouble } : {}
  })

  on('turn.complete', async ($, e, next) => {
    if (e.agentId === undefined) {
      void (async () => {
        const now = await look($)
        const isNew = now !== null && now.to_review > 0 && now.print !== before
        before = now?.print
        // Whoever has Hexcomb open sees the new changes there already.
        if (isNew && !(await isOpen($))) await update($, isOffered, () => true)
        if (now?.to_review === 0) await update($, isOffered, () => false)
      })()
    }
    return next(e)
  })

  on('session.state', async ($, e, next) => {
    const session = await $.session.id()
    const state = e.status === 'busy' ? 'working' : e.status === 'waiting' ? 'waiting' : 'done'
    const why = e.waitingFor ? WHY[e.waitingFor] : ''
    beat?.cancel()
    void tell($, session, state, why)
    if (state !== 'done') beat = $.clock.every(MINUTES * 24_000, () => void tell($, session, state, why))
    return next(e)
  })

  on('session.end', async ($, e, next) => {
    beat?.cancel()
    await tell($, e.sessionId, 'gone')
    return next(e)
  })

  on('prompt.submit', async ($, e, next) => {
    const sent = await within($, e.text, await read($, status))
    const done = await next(e)
    if (!('drop' in done)) {
      void markSent($, sent).then(async () => {
        // The prompt is empty now. What the user took out of it is offered again.
        if (e.origin.kind === 'composer') await update($, drafted, () => [])
      })
    }
    return done
  })

  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    const now = await read($, status)
    const inPrompt = await read($, drafted)
    const comments = now?.comments.filter(id => !inPrompt.includes(id)).length ?? 0
    // Hexcomb opens on the computer, so a phone has no use for the offer.
    const offers = e.surface !== 'mobile' && (await read($, isOffered)) && (now?.to_review ?? 0) > 0
    if (e.props.hasSurvey || !now || (!offers && comments === 0)) return next(e)
    const { Box, Button, Text } = $.ui.resolve(e)
    const press = async () => {
      const trouble = await review($, 'Pressed “Review in Hexcomb”')
      if (trouble) $.ui.toast(trouble)
    }
    return (
      <Box flexDirection="column">
        {comments > 0 && (
          <Box gap="sm">
            <Text>{plural(comments, 'comment')} from your review</Text>
            <Button key="send" label="Send to Claude" onPress={() => send($)} />
          </Box>
        )}
        {offers && (
          <Box gap="sm">
            <Text dimColor>
              {plural(now.to_review, 'change')} to review in {plural(now.files, 'file')}
            </Text>
            <Button key="review" label="Review in Hexcomb" onPress={press} />
            <Button key="later" label="Later" role="dismiss" onPress={() => update($, isOffered, () => false)} />
          </Box>
        )}
      </Box>
    )
  })
}
