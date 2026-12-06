# Interventions Module

`src/interventions.rs` manages geographically targeted, data-driven interventions built on `ixa::core_epi`. Configurations separate reusable **policies** (what an intervention does) from scheduled **interventions** (where, when, and with what acceptance a policy is active).

## Policies

The `policies` map in `input.json` defines named policies that interventions reference by name. Each policy supports any combination of:

| Field | Description |
|---|---|
| `redirect` | Map from source setting (`Home`, `Work`, `School`, `Community`) to a destination setting (e.g. `"Home"`) or weighted split (e.g. `{ "Home": 0.5, "Community": 0.5 }`). |
| `by_setting` | Optional setting category whose region scopes the policy (e.g. `"School"` or `"Work"`). When omitted, the policy scopes by a person's `Home` region. |
| `deactivate` | Boolean (default `false`). When `true`, accepting members are deactivated in redirected source settings using keyed deactivation so they are excluded from contact sampling while active. |
| `transmission` | Optional infectiousness/susceptibility multiplier applied in specified `settings` (either a single `factor` or separate `infectiousness` and `susceptibility` multipliers). |
| `isolation` | Optional time-based symptom isolation parameters (`delay_symptoms_to_isolation`, `minimum_isolation_duration`, `post_symptoms_isolation_duration`). |

## Scheduled Interventions

The `interventions` array schedules activations of named policies:

| Field | Description |
|---|---|
| `policy` | Name of a policy defined in `policies`. |
| `region` | Optional geographic scope: `"all"` (default), a 2-digit state FIPS code (e.g. `"56"`), or a 5-digit county FIPS code (e.g. `"18097"`). When nested regions both apply, the more specific region (county) takes precedence over state. |
| `acceptance` | Probability in `[0.0, 1.0]` that an eligible person follows the intervention (default `1.0`). |
| `start` | Simulation time when a time-based intervention starts. |
| `duration` | Optional duration before the intervention deactivates. |
| `every` | Optional repeat period for recurring schedules (e.g. `start: 3, duration: 2, every: 7` for weekends). |
| `threshold` | Alternative to `start`: activates when prevalence crosses a threshold (`{ "prevalence": 0.05, "metric": "infected" | "symptomatic" }`). |

## Execution

- Static, full-acceptance (`acceptance == 1.0`) time-based itinerary redirects without deactivation or transmission modifiers register directly with `ixa`'s `.clock_time(start..end)` modifier window.
- Dynamic or partial-acceptance interventions allocate a compliance slot (`AcceptsSlot0`..`AcceptsSlot15`), sample eligible members on activation, apply itinerary/transmission modifiers and keyed setting deactivation, and clear them cleanly on deactivation.
