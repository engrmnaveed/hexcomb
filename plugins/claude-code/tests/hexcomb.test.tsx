import type { On } from 'claude-code'
import { expect, mock, test } from 'claude-code/testing'

const STATUS = {
  version: 1,
  folder: '/work/orchard',
  branch: 'agent/heights',
  files: 2,
  changes: 3,
  to_review: 3,
  print: 'a',
  notes: '/notes/orchard.json',
  comments: [] as number[],
  text: '',
}
const COMMENTS = { comments: [4, 7], text: 'Please address these review comments on the branch `agent/heights`.\n\n1. Why ten?\n' }
/** Comments as Hexcomb writes them, each with its number, the file, the line and the code. */
const written = (...all: [id: number, say: string][]) => ({
  comments: all.map(([id]) => id),
  text: `Please address these review comments on the branch \`agent/heights\`.\n${all
    .map(([, say], i) => `\n${i + 1}. src/tree.rs, line ${say.length}\n\n\`\`\`\nplant(1);\n\`\`\`\n\n${say}\n`)
    .join('')}`,
})
const BAND = {
  plugin: 'hexcomb',
  component: 'AbovePrompt',
  props: {
    hasSurvey: false,
    isCollapsed: false,
    isWorking: false,
    maxRows: 10,
    bodyColumns: 100,
    scroll: { offset: 0, bodyRows: 10 },
    view: {},
  },
} as const
const TURN = { reason: 'answer', answer: 'Done.', durationMs: 1, isAborted: false, turnId: 't' } as const
const TYPED = {
  command: 'hexcomb',
  args: '',
  origin: { kind: 'composer' },
  presentation: { isFullscreen: true, columns: 100 },
} as const

type Call = Record<string, unknown> & { tool: string }

/** Everything beneath the plugin: a computer with Hexcomb, and an app with a Terminal panel. */
function world(on: On, surface: 'desktop' | 'terminal', isInstalled = true) {
  const w = {
    status: { ...STATUS },
    ran: [] as string[],
    calls: [] as Call[],
    prompts: [] as string[],
    filled: [] as string[],
    draft: '',
    toasts: [] as string[],
    isRunning: true,
    canMark: true,
    notesAt: 1,
    clock: mock.clock(on),
  }
  mock.env(on, { HOME: '/home/me' })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('session.root', () => ({ value: '/work/orchard' }))
  on('session.id', () => ({ value: 's1' }))
  on('session.state', (_, e) => ({ status: e.status }))
  on('session.end', (_, e) => ({ sessionId: e.sessionId }))
  on('session.surfaces', () => ({ value: [surface] }))
  on('command.register', () => ({ value: { command: 'hexcomb' } }))
  on('turn.complete', (_, e) => ({ text: e.answer }))
  on('fs.stat', () => ({ value: { kind: 'file', size: 1, mtimeMs: w.notesAt, isLink: false } }))
  on('ui.toast', (_, e) => {
    w.toasts.push(String(e.text))
    return { value: undefined }
  })
  on('process.run', (_, e) => {
    const [name, ...args] = e.argv
    const said = (stdout: string, exitCode = 0) => ({
      value: { exitCode, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false },
    })
    // An app doesn't know the terminal's PATH, so only the installer's own place works.
    if (!isInstalled || name !== '/home/me/.local/bin/hexcomb') throw new Error('ENOENT')
    if (args[0] === '--help') return said('--status [folder]')
    w.ran.push(`${args.join(' ')}${e.init?.terminal ? ' (whole terminal)' : ''}`)
    if (args[0] === '--sent' && !w.canMark) return said('', 1)
    if (args[0] === '--sent') w.status = { ...w.status, comments: [], text: '' }
    return said(args[0] === '--status' ? JSON.stringify(w.status) : '')
  })
  on('tool.call', (_, e) => {
    const call = e as unknown as Call
    w.calls.push(call)
    if (call.tool.endsWith('run_in_terminal')) return { result: '{"tab_id":"c2","cwd":"/work/orchard"}\nStarted in new terminal tab "c2".' }
    if (call.tool.endsWith('list_terminal_tabs'))
      return { result: JSON.stringify([{ tab_id: 'c2', title: 'Hexcomb', is_running_command: w.isRunning }], null, 2) }
    return { result: {} }
  })
  on('prompt.submit', (_, e) => {
    w.prompts.push(e.text)
    return { text: e.text }
  })
  on('prompt.read', () => ({ value: { text: w.draft, cursor: w.draft.length } }))
  on('prompt.fill', (_, e) => {
    w.draft += e.text
    w.filled.push(e.text)
    return { isFilled: true, text: e.text, cursor: e.text.length }
  })
  return w
}

for (const surface of ['desktop', 'terminal'] as const) {
  test(`a review is offered only after Claude changed something (${surface})`, async ($, on) => {
    const w = world(on, surface)
    await $.session.start({ cwd: '/work/orchard', surface, isInteractive: true })
    await w.clock.settle()
    const ui = await $.ui.mount({ ...BAND, surface })
    expect(await ui.find({ key: 'review' })).toBeUndefined()

    // A turn that only talks is no reason to say anything.
    await $.turn.complete(TURN)
    await w.clock.settle()
    expect(await ui.find({ key: 'review' })).toBeUndefined()

    w.status = { ...w.status, print: 'b' }
    await $.turn.complete(TURN)
    await w.clock.settle()
    expect((await ui.find({ type: 'Text', text: /to review/ }))?.text).toBe('3 changes to review in 2 files')

    await ui.press({ key: 'later' })
    expect(await ui.find({ key: 'review' })).toBeUndefined()

    // Another turn without changes doesn't bring it back.
    await $.turn.complete(TURN)
    await w.clock.settle()
    expect(await ui.find({ key: 'review' })).toBeUndefined()
    await ui.unmount()
  })
}

test('in the desktop app, one press opens Hexcomb beside the chat, and only once', async ($, on) => {
  const w = world(on, 'desktop')
  await $.session.start({ cwd: '/work/orchard', surface: 'desktop', isInteractive: true })
  await w.clock.settle()
  w.status = { ...w.status, print: 'b' }
  await $.turn.complete(TURN)
  await w.clock.settle()
  const ui = await $.ui.mount({ ...BAND, surface: 'desktop' })
  await ui.press({ key: 'review' })
  await w.clock.settle()

  const run = w.calls.find(call => call.tool.endsWith('run_in_terminal'))
  expect(run?.command).toBe("'/home/me/.local/bin/hexcomb' --review --from Claude")
  expect(run?.cwd).toBe('/work/orchard')
  expect(w.calls.at(-1)).toMatchObject({ tool: 'mcp__ccd_view__show_pane', pane: 'terminal', tab_id: 'c2' })
  expect(await ui.find({ key: 'review' })).toBeUndefined()

  // It is open, so new changes show there, and asking for it again only brings it forward.
  w.status = { ...w.status, print: 'c' }
  await $.turn.complete(TURN)
  await w.clock.settle()
  expect(await ui.find({ key: 'review' })).toBeUndefined()
  await $.command.run(TYPED)
  expect(w.calls.filter(call => call.tool.endsWith('run_in_terminal'))).toHaveLength(1)

  // After it was closed, the next change is offered again.
  w.isRunning = false
  w.status = { ...w.status, print: 'd' }
  await $.turn.complete(TURN)
  await w.clock.settle()
  expect(await ui.find({ key: 'review' })).toBeDefined()
  await ui.unmount()
})

test('comments show up while they are written, and go to Claude once', async ($, on) => {
  const w = world(on, 'desktop')
  await $.session.start({ cwd: '/work/orchard', surface: 'desktop', isInteractive: true })
  await w.clock.settle()
  await $.command.run(TYPED)
  await w.clock.advance(2000)
  const ui = await $.ui.mount({ ...BAND, surface: 'desktop' })
  expect(await ui.find({ key: 'send' })).toBeUndefined()

  w.status = { ...w.status, ...COMMENTS }
  w.notesAt = 2
  await w.clock.advance(4000)
  expect((await ui.find({ type: 'Text', text: /comment/ }))?.text).toBe('2 comments from your review')

  await ui.press({ key: 'send' })
  await w.clock.settle()
  expect(w.prompts).toEqual([COMMENTS.text])
  expect(w.ran).toContain('--sent 4,7 /work/orchard')
  expect(await ui.find({ key: 'send' })).toBeUndefined()
  await ui.unmount()
})

test('in a terminal, Hexcomb takes the screen, and the comments wait in the prompt', async ($, on) => {
  const w = world(on, 'terminal')
  await $.session.start({ cwd: '/work/orchard', surface: 'terminal', isInteractive: true })
  await w.clock.settle()
  w.status = { ...w.status, ...COMMENTS }
  await $.command.run(TYPED)
  await w.clock.settle()
  expect(w.ran).toContain('--review --from Claude (whole terminal)')
  expect(w.filled).toEqual([COMMENTS.text])
  // They are in the prompt, so no button offers them as well, and opening Hexcomb again doesn't repeat them.
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' })
  expect(await ui.find({ key: 'send' })).toBeUndefined()
  await $.command.run(TYPED)
  expect(w.filled).toHaveLength(1)
  await ui.unmount()
  // Nothing counts as sent before the user has sent it.
  expect(w.ran.some(one => one.startsWith('--sent'))).toBe(false)

  await $.prompt.submit({ text: `First this:\n${COMMENTS.text}`, wait: false, origin: { kind: 'composer' } })
  await w.clock.settle()
  expect(w.ran).toContain('--sent 4,7 /work/orchard')
})

test('only comments that are in the prompt count as sent', async ($, on) => {
  const w = world(on, 'terminal')
  await $.session.start({ cwd: '/work/orchard', surface: 'terminal', isInteractive: true })
  await w.clock.settle()
  // The list in the first one looks as if another comment began there.
  const [why, plum, last] = ['Why ten? Do this:\n\n1. count\n\n2. plant', 'Plums, please', 'And water them']
  w.status = { ...w.status, ...written([4, why]) }
  await $.command.run(TYPED)
  expect(w.filled).toEqual([w.status.text])

  // Before Enter, the user goes back and writes one more, which stands before the other.
  w.status = { ...w.status, ...written([7, plum], [4, why]) }
  await $.command.run(TYPED)
  expect(w.filled).toHaveLength(2)
  expect(w.filled[1]).toContain(plum)
  expect(w.filled[1]).not.toContain('Why ten?')

  // A third one was written in another window, and nobody has put it into the prompt.
  w.status = { ...w.status, ...written([7, plum], [4, why], [9, last]) }
  await $.turn.complete(TURN)
  await w.clock.settle()
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' })
  expect((await ui.find({ type: 'Text', text: /comment/ }))?.text).toBe('1 comment from your review')
  // What others send leaves the prompt as it is.
  await $.prompt.submit({ text: 'It is noon', wait: false, origin: { kind: 'scheduled-trigger' } })
  await w.clock.settle()
  expect((await ui.find({ type: 'Text', text: /comment/ }))?.text).toBe('1 comment from your review')

  // The user may change the words in the prompt. It is the same comment.
  await $.prompt.submit({ text: w.draft.replace('Plums', 'More plums'), wait: false, origin: { kind: 'composer' } })
  await w.clock.settle()
  expect(w.ran.filter(one => one.startsWith('--sent'))).toEqual(['--sent 7,4 /work/orchard'])
  await ui.unmount()
})

test('comments that were deleted from the prompt are offered again', async ($, on) => {
  const w = world(on, 'terminal')
  await $.session.start({ cwd: '/work/orchard', surface: 'terminal', isInteractive: true })
  await w.clock.settle()
  w.status = { ...w.status, ...written([4, 'Why ten?']) }
  await $.command.run(TYPED)
  await $.prompt.submit({ text: 'Something else', wait: false, origin: { kind: 'composer' } })
  await w.clock.settle()
  expect(w.ran.some(one => one.startsWith('--sent'))).toBe(false)
  const ui = await $.ui.mount({ ...BAND, surface: 'terminal' })
  expect((await ui.find({ type: 'Text', text: /comment/ }))?.text).toBe('1 comment from your review')

  // Whoever copied them in Hexcomb and pasted them has sent them as well.
  await $.prompt.submit({ text: w.status.text, wait: false, origin: { kind: 'composer' } })
  await w.clock.settle()
  expect(w.ran).toContain('--sent 4 /work/orchard')
  await ui.unmount()
})

test('if Hexcomb cannot remember what was sent, the user hears about it', async ($, on) => {
  const w = world(on, 'desktop')
  w.canMark = false
  w.status = { ...w.status, ...written([4, 'Why ten?']) }
  await $.session.start({ cwd: '/work/orchard', surface: 'desktop', isInteractive: true })
  await w.clock.settle()
  const ui = await $.ui.mount({ ...BAND, surface: 'desktop' })
  await ui.press({ key: 'send' })
  await w.clock.settle()
  expect(w.prompts).toHaveLength(1)
  expect(w.toasts.join()).toContain('Claude has your comments')
  await ui.unmount()
})

test('Hexcomb hears what Claude does, for as long as it is true', async ($, on) => {
  const w = world(on, 'desktop')
  await $.session.start({ cwd: '/work/orchard', surface: 'desktop', isInteractive: true })
  await w.clock.settle()
  const heard = () => w.ran.filter(one => one.startsWith('--agent'))
  expect(heard()).toEqual([])
  await $.session.state({ status: 'busy' })
  await w.clock.settle()
  const working = '--agent working --from Claude --session s1 --for 10 /work/orchard'
  expect(heard()).toEqual([working])
  // It says so again before Hexcomb stops believing it.
  await w.clock.advance(9 * 60_000)
  expect(heard()).toEqual([working, working, working])

  await $.session.state({ status: 'waiting', waitingFor: 'permission prompt' })
  await $.session.state({ status: 'idle' })
  await w.clock.settle()
  expect(heard().slice(3)).toEqual([
    '--agent waiting --from Claude --session s1 --for 10 --why it asks for permission /work/orchard',
    '--agent done --from Claude --session s1 /work/orchard',
  ])
  // Finished once is enough.
  await w.clock.advance(60 * 60_000)
  expect(heard()).toHaveLength(5)
  await $.session.end({ reason: 'prompt_input_exit', sessionId: 's1', resume: { id: 's1' } })
  expect(heard().at(-1)).toBe('--agent gone --from Claude --session s1 /work/orchard')
})

test('without Hexcomb, nothing is offered, and /hexcomb says how to get it', async ($, on) => {
  const w = world(on, 'desktop', false)
  await $.session.start({ cwd: '/work/orchard', surface: 'desktop', isInteractive: true })
  await $.turn.complete(TURN)
  await w.clock.settle()
  const ui = await $.ui.mount({ ...BAND, surface: 'desktop' })
  expect(await ui.find({ type: 'Button' })).toBeUndefined()
  const said = await $.command.run(TYPED)
  expect(said.text).toContain('curl -fsSL https://16xlabs.com/hexcomb | sh')
  expect(w.calls).toEqual([])
  await ui.unmount()
})
