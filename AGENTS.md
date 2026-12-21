# Agent rules for the Ladybird SDE checkout

## Mandatory live web smoke test

Every new build of Ladybird SDE — CI, Flatpak releases, and Halcyon packages,
including the x86-64-v1 baseline profile — must pass the live web smoke test
before it is published:

```sh
scripts/test-web-smoke.py
# or against an installed/extracted engine:
LADYBIRD_ENGINE_HOST=/usr/lib/sde/bin/ladybird-engine-host scripts/test-web-smoke.py
```

The test must prove that the build can:

1. Load `https://en.wikipedia.org/wiki/Ladybird`.
2. Click a link on that page and successfully load the new page.
3. Load `https://news.ycombinator.com/` successfully.
4. Load `https://lwn.net/` successfully.

Do not skip this test or publish a build that fails it. Any page-loading problem
found by the test must be fixed before publishing. The test is wired into
`.github/workflows/ladybird-sde.yml`, `.github/workflows/flatpak-release.yml`,
and `scripts/test-browser-features.sh`; keep those hooks intact.
