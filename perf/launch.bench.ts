// Native desktop launch benchmark for Simpul using strobe.
//
// Usage:
//   bunx @hona/strobe bench perf/launch.bench.ts --head . --check
//   bunx @hona/strobe bench perf/launch.bench.ts --base origin/main --head .
//   bunx @hona/strobe record --bench perf/launch.bench.ts#first-frame --head .
import { bench, native } from "@hona/strobe"

const mainEntered = { match: "simpul-launch main.entered" }
const windowCreated = { match: "simpul-launch window.created" }
const firstPainted = { match: "simpul-launch frame.first.painted" }

export default bench({
  targets: {
    desktop: native("simpul"),
  },
  cases: {
    // Process spawn through the first GPUI canvas paint on the built-in sample.
    "first-frame": {
      targets: ["desktop"],
      primary: "launch.ready",
      metrics: ["launch.main", "launch.window", "cpu.work", "memory.app.private"],
      launch: {
        until: { milestone: "firstPainted" },
        milestones: {
          main: mainEntered,
          window: windowCreated,
          firstPainted,
        },
      },
    },
  },
})
