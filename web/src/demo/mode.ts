// The demo build (`pnpm build:demo`) runs the same app on recorded sample
// data. A build-time constant: in the normal build every demo branch is dead
// code and is left out.

export const DEMO: boolean = import.meta.env.VITE_PERMO_DEMO === "1";
