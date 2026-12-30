# Route Tools

Open **Route Tools** in the sidebar. Trajectory remembers the selected tab. The editor, file preview and undo history stay in memory when switching sections. Export unfinished work before quitting.

## Make a route

1. Find a place or enter latitude and longitude. For **Follow paths**, open **Routing data** and download a square around the map center. You can also import an uncompressed OpenStreetMap XML extract with nodes before ways (`.osm` or `.xml`, up to 128 MB). Add adjacent regions for longer trips. Select a saved area to frame its download square. Solid outlines show downloads and dashed outlines show the approximate extents of imported files. Toggle the dashed-square button to hide or show coverage. An area can contain water or other gaps without mapped paths.
2. Pick **Walk / Run**, **Hike** or **Cycle** and click to add waypoints. Walk / Run prefers mapped sidewalks and crossings. For a sidewalk tagged only on its street, the line uses the street geometry. Where separate ways exist, the engine follows their coordinates. Disconnected ways require a mapped connection. Try a wider area if a crossing is outside your download.
3. Switch to **Straight line** to cross unmapped ground. Dashed segments connect the exact clicked coordinates. Switching pencils or profiles only affects future segments. The distance button switches between kilometers and miles.
4. Drag a waypoint to move it, or drag a line to insert a waypoint. Click a waypoint to delete it or a segment to change its mode or profile. The right toolbar can reverse the route, add a return leg, close the last segment into a loop, or clear the draft.
5. Select **Export**. Review the actual output fields, then choose **Save as**. Choose a new filename. Trajectory will never replace an existing file.

| Shortcut | Action |
| --- | --- |
| Command or Ctrl + Z | Undo or cancel a pending calculation |
| Command or Ctrl + Shift + Z, or Ctrl + Y | Redo |
| Escape | Cancel an interaction or close an open panel |
| Shift + click a waypoint | Delete it |
| Delete or Backspace | Delete the selected or last waypoint |
| Option or Alt + click | Add a straight leg |
| [ or ] with the map focused | Select the previous or next waypoint or segment |
| Arrow keys and Space with the map focused | Pan and place a point at the center |

### Choose a hiking limit

Pick **Hike** and click **Max T3**. Choose the highest mapped difficulty you want to allow. The default is T3. Applying the choice saves it on this device. The button shows the current limit. If a waypoint needs a higher grade, choose **Review hiking difficulty** to review the warning and retry, or move the point. A higher setting always requires explicit action.

| Maximum | Mapped terrain included at that level |
| --- | --- |
| Strolling | Simple walking paths |
| T1 | Hiking on generally easy trails |
| T2 | Mountain trails with uneven ground and steeper slopes |
| T3 | Demanding mountain hiking with possible exposure, scree and hand support |
| T4 | Alpine routes with faint paths, exposed slopes and scrambling |
| T5 | Demanding alpine terrain, often unmarked, with serious exposure and possible steep snow |
| T6 | Difficult alpine terrain with very exposed climbing and potentially trackless ground |

The [OpenStreetMap SAC scale](https://wiki.openstreetmap.org/wiki/Key:sac_scale) describes mapped difficulty. Visibility and markings are separate tags. **Untagged ways remain eligible at every limit and may be dangerous.** An unrecognised, nonempty grade is excluded. Check local conditions, signs, weather, equipment and your skills. See [Swiss Alpine Club hiking safety](https://www.sac-cas.ch/en/training-and-safety/safety/safety-when-hiking/). A calculated line cannot establish safe passage.

The planner prefers easier options when distances are comparable. Place an intermediate waypoint directly on the path you intend to use. A junction can have several approaches of different grades. Raising the limit allows harder alternatives without forcing them. Walk / Run keeps to strolling, T1 and ungraded ways. Cycle excludes technical T4–T6 paths even when a bicycle tag is missing.

Choose **Recalculate existing Hike segments now** to update followed hiking legs as one undoable edit. By default, old geometry remains unchanged. Moving a point, reversing, closing a loop, retracing or rerouting checks the current setting whenever a hiking path is calculated. A fixed off-network hiking endpoint must be moved onto a permitted trail. If the calculation fails, the existing draft stays intact.

### Download and manage areas

- **Routing data** retains the 1, 3, 5 and 10 km squares. Use **Draw area on map** for a different size. Drag to draw, use the corners to resize or drag the centre to move the selection. **Square** constrains the dimensions. Scroll to zoom. Choose **Pan** to move the map, then **Draw** to draw again. Clear starts over. Cancel or Escape exits selection without editing the draft.
- Review the dimensions, enter a name and confirm **Download selected area**. Dimensions approximate ground distances at the centre latitude. Each side can measure 100 m to 60 km, with a total limit of 2,600 km². Choose one side of the date line at a time and stay within 85° latitude. Estimates are rough uncompressed XML sizes. Urban extracts can be much larger.
- Each section is about 10 km per side or smaller. The app sends one request at a time and reuses complete sections wherever possible. A group appears as one saved area. Only completed sections count as downloaded coverage. **Cancel after this section** preserves completed work. If a request fails, use **Retry** when the service is available. After restarting the app, use **Resume** on the saved row.
- Public Overpass downloads have a 15-second pause between requests and local limits of 36 requests and approximately 256 MiB of XML per 24-hour window. Each response is limited to 48 MiB. A rate limit stops the job. Wait at least a minute or longer if the service asks. Choose smaller areas for dense networks. For sustained use, configure your own compatible HTTPS endpoint with `TRAJECTORY_OVERPASS_URL` or import regional OSM XML. See [Overpass shared use](https://dev.overpass-api.de/overpass-doc/en/preface/commons.html).
- Click a saved area to frame it or use its trash button for one copy. For several, choose **Select**, toggle rows or select all, check the estimated space to recover, then choose **Delete selected** and confirm once. Escape backs out of confirmation or selection. Shared data counts only when its last reference is removed. Original imports and route history stay intact. The space estimate counts file bytes and can differ from the change in free disk space.

### Choose Map Storage

Open **Settings → Map Storage** or **Route Tools → Routing data → Map Storage**. The panel shows the full folder path, availability, the number of saved areas, their combined file sizes and free space on that volume. Shared files count once. **Open Folder** opens the current directory using the operating system's file manager.

The default is the existing `routing` folder under the app's local data directory. **Choose Folder** uses the native directory picker. Select a dedicated directory on an internal or mounted external drive. A folder containing existing Trajectory downloads can be used directly. A loose XML file still needs **Import .osm or .xml**.

- **Move Existing Maps** shows the transfer amount and checks free space and file conflicts. The app copies map files and compares the bytes before changing locations. It removes the originals only after the new configuration is saved. You can cancel until the final commit. Leave both drives connected. If a filename or area ID conflicts, use a separate folder. Existing files are never overwritten.
- **Use Selected Folder** switches to that folder immediately and leaves the old copies in place. This option also works with readable, write-protected storage.
- **Cancel** keeps the current location. **Restore Default Location** offers the same move or switch choices for the original folder.

Finish or pause downloads before changing folders. Read-only storage can display and route over saved maps. To resume downloads or remove data, unlock the drive or select a writable location. If a drive is missing, reconnect it and choose **Retry** or wait for automatic detection while Map Storage or Route Maker is open. A missing custom folder is never recreated or silently replaced. On Unix, if a folder is deliberately replaced, reselect the new folder to confirm it.

The preference and public download limits stay with this installation. Your activity import folder, database and settings remain in their original locations. Incomplete groups and shared files move with the maps. A forced quit or drive failure can leave extra copies or hidden staging files. Verify which folder is active before cleaning up any extra files.

### Offline routing and display

Routing works locally on saved extracts. Use the **Offline roads and trails** button or checkbox in Routing data to switch to a locally drawn network with no background tile requests. Zoom in to see roads, paths and dashed T4–T6 ways. These lines show network geometry across profiles. Direction, access and the selected grade still apply when planning. A dense viewport can show a subset until you zoom in.

This layer has no terrain shading, contours, labels or full basemap. Standard and reduced map styles still need internet for tiles. Place names require an online search. Latitude and longitude work offline. Trajectory does not bulk-download raster tiles. See the [OpenStreetMap tile policy](https://operations.osmfoundation.org/policies/tiles/).

### Routing and network use

The embedded Rust engine uses A* over locally cached OpenStreetMap ways, with edge projection for snapping. It checks mapped access, barriers, directional tags, bicycle one-way rules and supported turn restrictions through a via node. Hiking favors trails. Cycling favors cycleways and paved surfaces. Snap distance is limited to 150 m. Follow paths checks the first click immediately. If the start fails, click a different path. A failed destination leaves the previous waypoints intact. Drag a waypoint to correct it. Downloading or importing a new area retries the pending edit automatically. For Walk / Run and Cycle, existing fixed endpoints can include short links to the nearby network. Failed calculations leave the draft unchanged. Retry with another region or explicitly draw the failed leg straight.

Map coverage and tagging vary. The engine does not evaluate time-dependent rules, turn restrictions through multiple ways or live closures. Check local signs. Elevation comes from file samples or mapped node heights where supplied. Missing heights and gaps are excluded from elevation changes. Distances use every coordinate, excluding gaps between disconnected parts.

Files, route calculations, coordinate searches and saved routing data work locally. The two online map styles request tiles from OpenStreetMap, which receives the viewed area. Tiles require internet. Place-name searches send the submitted text to [Nominatim](https://nominatim.openstreetmap.org/). To use your own compatible HTTPS search endpoint, set `TRAJECTORY_NOMINATIM_URL`. Area downloads request a bounding box from [Overpass](https://overpass-api.de/). These public services can be unavailable or rate limited. No API key or external routing server is required. Remove cached extracts in **Routing data**. Removing a cached copy leaves the original file intact.

Routing data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright), available under the [Open Database License](https://opendatacommons.org/licenses/odbl/1-0/). The map also displays attribution for its active tile provider.

## Convert and clean files

Drop one file on **File Converter** or use **Browse Files**. File processing stays on your device. The local preview supports GPX tracks and routes, FIT Courses and GPS-containing FIT Activities. Files are limited to 128 MB, one million GPS coordinates and 10,000 parts. Very large imports have a reduced map preview. Exports and statistics retain the complete data. A FIT file must contain a single complete stream with a valid checksum.

**Open in Route Maker** copies the geometry into the draft. Each continuous imported part starts as one editable line with its full set of coordinates. Undo restores the previous draft. The converter keeps the original available.

- **Preserve Existing Metadata** keeps supported metadata. With the original format and all data selected, an unchanged FIT file or standard GPX 1.1 file can be copied byte for byte, including private extensions.
- **Edit Existing Metadata** changes the selected fields. The filename and the name stored in the file are independent. Review conversion warnings for unsupported extensions and fields.
- **Clear All Metadata and Start Fresh** strips original metadata, device information, hidden extensions and absolute timestamps. Enter any new values. Sensor and elevation controls are independent. GPS coordinates, intervals and retained readings can still identify a person or location.

[GPX 1.1](https://www.topografix.com/GPX/1/1/) tracks preserve track segments. Route export writes one route per continuous part. The required creator defaults to Trajectory. Supported point sensor data uses Garmin TrackPointExtension and Trajectory XML extensions.

[Garmin FIT Courses](https://developer.garmin.com/fit/file-types/course/) contain a File ID, Course, Lap, timer events and GPS records. Course records need timestamps. Missing ones use one-second ordering intervals with a default origin of 2000-01-01 UTC if no date is specified. These values describe course order. They are excluded from recorded duration. FIT rounds coordinates to semicircles and timestamps to seconds. Trajectory uses FIT memo messages for additional fields and segment boundaries. Other software may ignore these and join gaps. A planned course never enters activity statistics.

[Recorded FIT Activities](https://developer.garmin.com/fit/articles/file-types/activity.html) retain their file type by default. Selecting **FIT Course** explicitly creates a navigation file. A fresh Activity retains measured intervals on a new timeline. Filtering may remove developer fields, device messages, auxiliary events and unsupported summary fields. The review shows changes before the native save dialog. A saved Activity can be picked up by the scanner if you intentionally save it inside the activity import folder.

## Verification

`npm run check` runs editor and file tests, including a synthetic Activity generated by the Garmin JavaScript SDK. The SDK independently checks the Rust encoder's FIT CRC and decodes the exported messages. It is only a development dependency. Live public-service tests are opt-in.

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml routes::tests::network -- --ignored
cargo test --locked --manifest-path src-tauri/Cargo.toml routes::tests::real_sidewalks -- --ignored
```
