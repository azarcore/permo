// The look shared by the app's dialogs (signing, override; shadcn Dialog).

/** The dialog box: scrolls when tall; on a phone it fills the screen. */
export const DIALOG_CONTENT =
  "max-h-[calc(100dvh-2rem)] gap-5 overflow-y-auto sm:max-w-xl max-sm:top-0 max-sm:left-0 max-sm:h-dvh max-sm:max-h-none max-sm:max-w-none max-sm:translate-x-0 max-sm:translate-y-0 max-sm:rounded-none max-sm:p-4";

/** The row of buttons at the end of a step: the primary action first. */
export const DIALOG_ACTIONS = "flex flex-wrap items-center gap-2 pt-1";
