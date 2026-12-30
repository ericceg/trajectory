# Offline OSM routing fixtures

These extracts and the coordinates in `expected.json` are © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright), distributed under the [Open Database License 1.0](https://opendatacommons.org/licenses/odbl/1-0/). This data license is separate from the application source license.

Each numbered XML file keeps a complete highway way with its original OSM node IDs, coordinates, available tags and referring restrictions from the local sample. The two branch files preserve alternate paths at junctions. `Roselette.osm` retains the original 3 km Overpass response. The server's `osm_base` snapshot time is in each XML file. Data may have changed since extraction.

The expected coordinates were read in node-reference order by an independent Python XML parser. Distances are sums of great-circle segment lengths with radius 6,371,000 m, rounded to a millimetre for regression comparison. This precision tests the software and says nothing about surveyed accuracy. The array order is longitude, latitude. The [verification report](../../../INTEGRATION_REPORT.md) shows latitude first for people entering points in the UI.

Run `cargo test --locked --manifest-path src-tauri/Cargo.toml routes::alpine_tests` from the project root. The tests read local files only. The fixtures are test inputs and are never read by the packaged app.
