# Trajectory Route Tools with Alpine hiking

## Outcome

This separate build starts from `release-output/trajectory-0.1.7-route-tools/`. It retains the original `com.trajectory.desktop` application identifier and the internally consistent `0.1.6` version. The Rust manifest and lockfile add `fs2` 0.4.3 for disk space reporting. Frontend dependencies, activity parsing and database schemas are unchanged. The original integrated source, app and DMG remain available. All launches used temporary profiles. The build was neither installed nor published.

The Apple Silicon app and disk image are in `artifacts/` with a source-only ZIP, verification log and checksums. The DMG contains `Trajectory.app` and an Applications shortcut. The app has a local ad-hoc signature. It has no Developer ID signature or Apple notarization. Gatekeeper may prompt or block launch on other Macs.

## Roselette diagnosis and resolution

A new 3 km extract centred on **45.7629, 6.6918** reproduced the failure in a disposable copy of the original code. Both directions and the reported summit click failed because the graph discarded hiking edges above T3 at load time. The failure surfaced as “no accessible way” even though the OSM geometry existed. The path's poor visibility and lack of trail markings were independent of the grade exclusion.

Temporarily admitting T5 alone in the original copy restored 85 coordinates and 979.784 m each way. The production implementation now keeps the grade with the edge. It checks a user-selected limit when projecting clicks and traversing paths. The same saved XML works without a redownload.

| Test | Expected | Observed |
| --- | --- | --- |
| Col de la Fenêtre 45.7634275, 6.6892359 to the actual end of [way 970192900](https://www.openstreetmap.org/way/970192900) at 45.7707817, 6.6907367 | Full T5 geometry in either direction | 85 coordinates, 979.784 m both ways |
| Reported Aiguille de Roselette click 45.7707248, 6.6906970 to the col | Project onto the same trail slightly inside its end | 85 coordinates, 978.181 m both ways at T5. T3 and T4 reject this click with a T5 explanation |
| Shared northern junction at T4 | A legal alternate approach may be available | 2,133.178 m via the T4 approach. The T5 interior was excluded. T3 reports that this junction needs T4 |
| Two independent files containing ways 970192900 and [192742584](https://www.openstreetmap.org/way/192742584) | Join at the shared OSM node with T5 enabled | 126 coordinates, 1,583.028 m both ways. T4 cannot traverse the T5 section |

Select **Hike → Max T3**, review the alpine warning and explicitly enable **T5** to allow this trail. A waypoint within the trail distinguishes it from the junction. This checks the mapped geometry only. Conditions and access can change. See the [OSM grade definitions](https://wiki.openstreetmap.org/wiki/Key:sac_scale) and [Swiss Alpine Club safety advice](https://www.sac-cas.ch/en/training-and-safety/safety/safety-when-hiking/).

## Routing changes

- The selector covers strolling and T1–T6. It defaults to T3 and remembers a validated choice locally. T4–T6 require an explicit confirmation with exposure and skill information. Changing the setting leaves old geometry intact unless recalculation is requested.
- Weighted A* prefers easier equivalent options. Snapping uses the original 150 m ceiling, with a guard against shifting a deliberate click from a blocked trail to an adjacent way. Limits apply to starts, endpoints, both directions, leg changes, insertion, dragging, deletion, loop closure, return legs and recalculation. A failed edit leaves the immutable draft unchanged. A fixed Hike endpoint cannot silently acquire a straight connector. Deliberate manual drawing remains available.
- Untagged ways remain eligible. An unrecognised nonempty grade is excluded. Walk / Run retains its sidewalk preference and ordinary walking scope. Cycle rejects T4–T6 even without `bicycle=no`. Visible or dashed lines do not imply access.
- Numeric OSM node, way and restriction IDs deduplicate overlapping files, newest saved geometry first. The router enforces profile and directional access, barriers, one-way rules and supported via-node restrictions. A connectivity index distinguishes missing graph connections from blocked traversal. Diagnostic searches can identify the minimum higher connecting grade without returning an over-limit route.
- A 0.005° grid indexes physical segments, including blocked ones. Snaps inspect nearby cells. Very long segments use a separate bounded-index fallback. Offline map queries use the same grid. No specific Alpine way ID or coordinate appears in production routing logic.

## Alpine test results

Each permitted row was checked offline in both directions, point by point against the source order, at the mapped grade and again one level below. The lower setting rejected that way. Synthetic cases test strolling through T6 at all limits, private access, unknown grades, directional travel and parallel alternatives. The real denial used `access=no`. Distances are horizontal haversine sums, with millimetres shown for regression comparisons only.

Coordinates below use latitude, longitude. The expected column comes from an independent XML calculation. Actual shows forward and reverse distances in metres. The full local networks were also exercised in a macOS WebView through native route commands, using intermediate waypoints to select the named way.

| Area and terrain | OSM way | Start → end | Expected | Actual forward / reverse |
| --- | --- | --- | --- | --- |
| France · Roselette, bad visibility and unmarked | [970192900](https://www.openstreetmap.org/way/970192900) | 45.7634275, 6.6892359 → 45.7707817, 6.6907367 | T5 · 979.784 m | 979.784 / 979.784 · 85 points |
| France · adjacent T4 approach, unmarked | [192742584](https://www.openstreetmap.org/way/192742584) | 45.7707817, 6.6907367 → 45.7726531, 6.6862105 | T4 · 603.244 m | 603.244 / 603.244 · 42 points |
| France · Mont Blanc, Chemin sous le Bois | [242710821](https://www.openstreetmap.org/way/242710821) | 45.8955433, 6.8215849 → 45.8955728, 6.8190277 | T1 · 200.532 m | 200.532 / 200.532 · 12 points |
| France · Mont Blanc, mountain path | [242710860](https://www.openstreetmap.org/way/242710860) | 45.8768533, 6.8284469 → 45.8896779, 6.8364520 | T3 · 2322.063 m | 2322.063 / 2322.063 · 161 points |
| France · Mont Blanc, closed track | [50001078](https://www.openstreetmap.org/way/50001078) | 45.9050037, 6.8316475 → 45.9008647, 6.8185826 | Deny access | Denied for all profiles |
| Switzerland · Bernese Oberland, very poor visibility | [230956132](https://www.openstreetmap.org/way/230956132) | 46.5657041, 7.9733276 → 46.5630032, 7.9749204 | T4 · 805.196 m | 805.196 / 805.196 · 101 points |
| Switzerland · Eiger-Westflanke | [242209214](https://www.openstreetmap.org/way/242209214) | 46.5770297, 7.9850703 → 46.5764124, 7.9834277 | T6 · 178.857 m | 178.857 / 178.857 · 19 points |
| Italy · Dolomites, long winding trail | [119831918](https://www.openstreetmap.org/way/119831918) | 46.5999747, 12.3172171 → 46.6141983, 12.3033280 | T2 · 4567.750 m | 4567.750 / 4567.750 · 460 points |
| Italy · Dolomites, technical trail | [413019199](https://www.openstreetmap.org/way/413019199) | 46.6163812, 12.3009124 → 46.6134372, 12.2957386 | T6 · 565.767 m | 565.767 / 565.767 · 37 points |
| Austria · Tyrol, rocky Goetheweg | [47930523](https://www.openstreetmap.org/way/47930523) | 47.3158354, 11.4029240 → 47.3126819, 11.3890962 | T2 · 1462.982 m | 1462.982 / 1462.982 · 115 points |
| Austria · Tyrol, connecting Goetheweg | [121523144](https://www.openstreetmap.org/way/121523144) | 47.3126819, 11.3890962 → 47.3120768, 11.3840046 | T2 · 449.362 m | 449.362 / 449.362 · 176 points |
| Austria · Tyrol, Kärntnersteig | [166627633](https://www.openstreetmap.org/way/166627633) | 47.3070537, 11.3648307 → 47.3097855, 11.3576658 | T3 · 993.252 m | 993.252 / 993.252 · 200 points |
| Germany · Bavarian Alps, Jubiläumsgrat ridge | [26760784](https://www.openstreetmap.org/way/26760784) | 47.4209748, 10.9953922 → 47.4216676, 11.0340700 | T6 · 3236.923 m | 3236.923 / 3236.923 · 104 points |
| Slovenia · Julian Alps, rock | [39354739](https://www.openstreetmap.org/way/39354739) | 46.3897140, 13.8370455 → 46.3902088, 13.8510448 | T5 · 2208.919 m | 2208.919 / 2208.919 · 321 points |

### Interpreting the network results

Seven 3 km Overpass snapshots represent six countries. The `osm_base` time was 2026-12-30 00:38:19 UTC at Roselette and 00:39:20 UTC at the other six sites. The [offline fixtures](src-tauri/fixtures/alps/README.md) preserve the relevant geometry, tags and branch cases. Data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright), under [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/). These samples cannot establish coverage throughout the Alps.

In the full networks, five evenly spaced interior waypoints left room for two shorter, permitted alternatives. Both directions gave the same distance in each test.

| Trail | Route with evenly spaced waypoints | Additional waypoints on the intended branch | Result |
| --- | --- | --- | --- |
| Dolomites 119831918 | 4,279.036 m, 428 points via [1152367463](https://www.openstreetmap.org/way/1152367463) and [1177552700](https://www.openstreetmap.org/way/1177552700) | 46.6066212, 12.3083611 and 46.6110545, 12.2984716 | 4,567.750 m, all 460 points |
| Tyrol 47930523 | 1,426.259 m, 118 points via [1081206638](https://www.openstreetmap.org/way/1081206638) | 47.3137187, 11.3938367 | 1,462.982 m, all 115 points |

The tests retain both outcomes. A waypoint inside a branch is more precise than one at a common junction. Incomplete map coverage, conflicting or absent tags, conditional restrictions, restrictions spanning multiple via ways and current closures remain limitations. Follow paths never fills a disconnected hiking route with an automatic straight segment.

## Saved areas and custom downloads

**Select** changes each area row into a checkbox target. The selection shows the count and unique bytes recoverable, including descriptors. Shared XML is counted only after selecting its last owner. One confirmation submits all IDs. The native command validates the complete batch, stages each area's files, rolls back failed renames and reports failed areas. It invalidates the graph once and returns the refreshed list to update coverage. Imported originals, route documents, drafts and history remain independent.

The 1, 3, 5 and 10 km presets remain available. **Draw area on map** isolates drawing from waypoint edits. Resize, move, square, pan, zoom, clear and Escape work in the standard or expanded map. The review includes a name, dimensions, area, section count and rough size estimate. Completed sections survive cancellation after a section, an interrupted session or a network failure. Resume retries the remaining work.

The router computes each shared boundary once. Each request obtains complete highway ways, referenced nodes and referring restriction relations. Validated XML is committed before the group manifest at `areas/<id>.json` in the active map folder. A group can reuse an existing section or a set covering an entire cell. A partial overlap can require fetching a whole boundary cell. Imported extents alone cannot prove complete coverage.

### Limits and source selection

- Each side spans 0.1 to 60 km, with at most 2,600 km² and 36 sections of approximately 10 km per side or smaller. Selections stay on one side of the date line and within 85° latitude. Sizes are approximate. Dense urban cells may exceed the 48 MiB response limit.
- The default public Overpass endpoint gets one request at a time with a 15-second pause between requests. A local 24-hour window gates new requests after 36 attempts or 256 MiB of XML. The last response may cross the byte threshold. HTTP 429 pauses the job for at least a minute and requires a resume. Usage stays in the installation's default directory across storage changes. See [Overpass shared-use guidance](https://dev.overpass-api.de/overpass-doc/en/preface/commons.html).
- Bounded incremental XML fits this desktop workflow because the parser already consumes complete ways and local imports. Regional PBF is more efficient for repeated large areas, but it needs a regional download, filtering and a decoder. This build supports uncompressed OSM XML up to 128 MB per import. For sustained loads, filter regional extracts to XML externally or use a self-hosted HTTPS endpoint via `TRAJECTORY_OVERPASS_URL`.
- **Offline roads and trails** draws local vector geometry at zoom 10 or closer, up to 18,000 visible segments per query. Zooming in can reveal additional lines. This layer omits terrain, contours, labels and other basemap features. The normal online styles are unchanged. Place-name search requires a connection. No offline raster tile collection is performed. See the [OpenStreetMap tile policy](https://operations.osmfoundation.org/policies/tiles/).

## Measured large downloads and offline routing

Two real downloads centred at **45.965, 7.78** near Monte Rosa completed with separate groups. Times below include download and section publication. XML and JSON sizes are logical file bytes. A reopened router read each finished area independently without the other group or any network request.

| Square | Sections | XML bytes | Manifest bytes | Total bytes | Elapsed |
| --- | --- | ---: | ---: | ---: | ---: |
| 20 × 20 km | 4/4 | 5,040,195 | 665 | 5,040,860 | 25.58 s |
| 50 × 50 km | 25/25 | 57,021,163 | 2,828 | 57,023,991 | 374.33 s |

The 20 km run deliberately closed and reopened the cache after section 2. The 50 km run saved 12 sections in 100.79 s before an HTTP 429 response. After backing off and reopening the persisted job, sections 13–25 took 184.85 s. The end-to-end time uses the timestamp IDs from area creation to the final XML commit, including the interruption. The early measurements used 8-second pacing. The release increases the delay to 15 seconds. These observations are specific to the test area and server load.

| Isolated group | Cold graph | 1,000 snaps at start | Warm route | Peak resident bytes in earlier sample | Forward route |
| --- | ---: | ---: | ---: | ---: | --- |
| 20 × 20 km | 65.915 ms | 52.485 ms | 2.459 ms | 33,636,352 | 305 points, 4,159.161 m |
| 50 × 50 km | 772.326 ms | 58.304 ms | 6.960 ms | 256,196,608 | 355 points, 5,469.843 m |

Timings are single runs of the final optimised Rust tests on Apple Silicon. Resident memory comes from an earlier optimised run of the same cached routes before adding configurable storage. It covers the test process only. The graph remains combined in memory, so the total number and density of saved networks still matter.

Both offline routes began at 46.0238930, 7.7482485 in Zermatt, by ways 1445454303, 22327874 and 54858957. Both also routed in reverse. No single section contained both endpoints.

- The 20 km route crossed sections 3 and 4 to 46.0134171, 7.7882867 on way 1421563745.
- The 50 km route crossed sections 18 and 13 to 45.9980565, 7.7542444 on way 296193028. A separate native test resumed a 24/25 group from cached coverage, deleted the original owner and repeated the route successfully.

## Map Storage

Open **Settings → Map Storage** or **Route Tools → Routing data → Map Storage**. The panel reports the active path, unique file bytes, area count, volume free space and access state. Users can choose a folder through the native directory picker, open the current folder, restore the default, retry a missing drive or choose a replacement location. See [the user guide](docs/ROUTE_TOOLS.md#choose-map-storage).

### Switching and moving

1. Without a preference, the router continues to use `routing` under the application's local data directory. A custom path points directly to the chosen folder. Only valid legacy descriptors with a matching XML file and grouped descriptors with recognised sections enter the inventory. Unrelated files, source imports and symlink entries stay outside map management.
2. The preview checks the existing and destination inventories, conflicts and available bytes. **Use Selected Folder** reads the destination immediately and keeps the original files. **Cancel** leaves the active location unchanged. **Move Existing Maps** requires writable storage at both ends. Choose an empty destination if an area ID or a filename conflicts, even when the files seem identical.
3. A background operation holds an exclusive lock for the switch. Downloads, imports, graph work, overlays and deletion hold shared access to the active router. A busy operation causes a retryable error. The app copies unique files once in 256 KiB chunks, reports byte progress over a Tauri channel and syncs temporary files. It publishes XML before descriptors without overwriting existing paths, then reopens both sides to compare every byte and checks the inventory.
4. Cancellation or a handled failure before the settings commit preserves the original files and active location. The app attempts to remove its staged copies. A serialized, atomic settings update then saves `mapStoragePath` and an optional Unix directory identity. Source cleanup runs only after commit. Failed cleanup is reported and can leave extra copies. A forced quit or disconnected disk can leave temporary files or duplicates, so check the active location before removing any remnants.
5. A fresh router and one state update replace the saved areas, graph and coverage while preserving drafts. The default folder still holds the public download usage record. The activity database, import settings and unrelated preferences remain local. Normal scans update their timestamp without reverting another settings change.

The app never creates a missing custom directory or silently switches to the default. It can use readable maps on a locked volume and blocks writes. The settings and route views refresh on focus, visibility changes and periodic checks. A reconnect timeout during testing led to polling unavailable locations while the window is hidden. A subsequent mounted-volume test passed. Operating systems can suspend timers in the background. On Unix, a different directory at the same path may require reselection.

### Storage tests

| Scenario | Result |
| --- | --- |
| Default, existing custom folder, restart and restore | The same saved files routed after reopening the storage manager. Restoring the default invalidated the previous network. |
| Shared sections, imports, incomplete groups and usage limits | Unique bytes matched, groups and resumption survived a round trip, imported originals and unrelated files stayed unchanged. The usage file stayed local. |
| Cancellation, lost progress channel and concurrent reader | Cancellation in copying, verification or immediately before commit preserved the old location. An interrupted channel rolled back. A held reader blocked switching. |
| Filename and ID collisions, insufficient or unknown free space | Rejected, including a conflicting file created during copying. The capacity test injected free-byte counts to avoid filling a real disk. |
| Changed contents with identical length | Byte comparison rejected the move before any source deletion. |
| Disconnection and return | A missing custom path stayed missing, with no fallback. Retry and automatic rediscovery worked after mounting the disposable image. |
| Read-only mounted HFS+ image | A path with spaces and Unicode characters showed free space and a saved area. T5 routed offline. Writes were disabled. Cancel and switch without moving were exercised. |
| Writable mounted HFS+ image | The UI moved the maps to the default location, preserving preferences and an unrelated file. The source pair was removed. Overlay and offline routing returned the expected network and 85 points. |

## Code and verification

| Scope | Main files |
| --- | --- |
| Route weights, topology, editing, IPC | `src-tauri/src/routes/{graph,edit,routing,mod}.rs`, `src/routes/{Difficulty,RouteMap,Controls}.tsx` and `store.ts` |
| Grouping, shared files, downloads and offline display | `src-tauri/src/routes/routing/areas.rs`, `src/routes/{AreaSelection,LocalNetwork}.tsx`, `layers.ts`, `model.ts`, `styles.css` and `src/lib/useManagedMapLibre.ts` |
| Map Storage and preferences | `src-tauri/src/routes/routing/storage.rs`, `src-tauri/src/{main,models,settings,scanner}.rs`, `src/routes/MapStorage.tsx`, `src/pages/SettingsPage.tsx`, `src/store/useUiStateStore.ts` and `src/types.ts` |
| Regression tests and docs | `routes/alpine_tests.rs`, `routing/storage/tests.rs`, tests in `areas.rs`, `src-tauri/fixtures/alps/`, `scripts/routeTools.test.mjs`, [developer guide](docs/DEVELOPER_GUIDE.md) and [Route Tools guide](docs/ROUTE_TOOLS.md) |

### Automated checks

The release was built on arm64 macOS with Node 26.5.1, npm 11.17.0 and Rust 1.98.1. From the source root, run the following commands in order.

```sh
npm ci
npm run check
npm run build
npm run tauri -- build --ci --bundles app -- --locked
```

- The checks passed version alignment, TypeScript, Rust compilation and formatting, 25 activity tests, 4 map worker tests, 7 editor and conversion tests, and 77 regular Rust tests. Five Rust tests are opt-in. The JavaScript suite invokes one of them for Garmin FIT SDK compatibility.
- Separate opt-in checks during development exercised the live services and sidewalk routing, returning 39 and 16 coordinates respectively. The other two opt-in tests cover live area downloads and offline replay of cached areas. The shared service initially rate-limited the larger test. Resumption finished the group. The final offline replay passed for both sizes without repeating the downloads.
- The frontend build and the locked Tauri Apple Silicon build succeeded. Nonblocking warnings included npm's install-script notice and the frontend bundle size. The app is locally signed. Check `artifacts/verification.txt` and `artifacts/SHA256SUMS` in the local release for evidence and hashes.

### Native application

Thirteen scenarios ran in a native macOS WebView with disposable profiles. The automation build used a separate identifier and a test bridge outside the release tree. Its compiled frontend matched the release frontend. The bridge is absent from the shipped app.

- Tested grade review and persistence, recalculation, reversal, branch choice in seven Alpine networks, legacy data, offline display without tile requests, all three profiles, custom selection in both layouts, grouped resumption, service errors and the three mounted-volume scenarios.
- In dark mode the bulk test deleted 250 of 251 saved areas and kept the last one. The measured UI sequence included two clicks and took 266 ms on this run. Other cases covered selection cancellation, framing, recovery of shared space, undo and preservation of original imports.
- Tested onboarding, activity scans, maps, charts, all 13 analytics examples, light and dark appearance, navigation, unavailable tiles and search, draft retention, undo and redo, mixed routes, loop and return edits, export review, GPX and FIT reading, saving and reopening, and refusal to overwrite files.

Separately, the **unmodified release app** ran twice after the fallback app in the same temporary profile. The two synthetic activities kept all 184 sample IDs, recorded values and activity IDs. Database integrity and foreign keys passed. Configured preferences, input files and the old routing pair were preserved. The DMG passed `hdiutil verify`. A read-only mount confirmed the Applications link, code signature and byte-identical app contents. The previous build's published local checksums still match.

### Delivery and limits

The clean source archive and the separate GitHub-ready directory contain the source tree, test fixtures, project workflows, licenses and documentation. They exclude installed dependencies, generated outputs, local profiles, Git history and release binaries. The geographic fixtures are public OSM data. Testing used synthetic activities. No upload or installation was performed.

Windows and Linux builds, physical removable hardware and manual interaction with the OS folder picker and file manager remain unverified. The implementation uses Tauri's native directory picker, platform-specific file managers and portable disk space reporting. Drive behavior was exercised with mounted macOS disk images and temporary directories. A normal launch shares the existing app identifier and profile. Keep a backup before switching builds. Export drafts before quitting.
