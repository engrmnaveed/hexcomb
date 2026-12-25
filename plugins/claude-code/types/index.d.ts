/** What `hexcomb --status` says about a folder. */
export type Status = {
  version: 1
  folder: string
  branch: string
  files: number
  changes: number
  to_review: number
  /** Different whenever a change comes, goes or becomes another one. */
  print: string
  /** The file that changes with every mark and comment. */
  notes: string | null
  /** Comments that Claude hasn't seen, as numbers and as one text. */
  comments: number[]
  text: string
}

declare module 'claude-code' {
  interface PluginState {
    hexcomb: {
      status: Shaped<Status | null>
      /** Claude changed something since the user last looked. */
      isOffered: boolean
      /** Comments that were put into the prompt, so they aren't offered a second time. */
      drafted: number[]
      /** The tab of the desktop app's Terminal panel in which Hexcomb runs. */
      tab: string | null
    }
  }
}
