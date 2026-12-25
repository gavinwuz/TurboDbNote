# Changelog

Release notes are generated from the version sections below.

## [Unreleased]

## [0.1.26] - 2026-12-25

- Open each utility in its own navigation tab, preserving independent tool state and reusing an existing tab on repeated clicks.
- Save and restore complete URL-signing examples, including source type, raw input, extracted parameter rows, signing rule and key. Reset all signing fields when creating a new profile and auto-detect URL, JSON, CSV and form input.
- Add batch Unix timestamp conversion with seconds/milliseconds detection, UTC/local output and copyable line-aligned results.

## [0.1.25] - 2026-12-24

- Send HTTP requests directly from Send without a second write-request confirmation; retain validation, in-flight guards and error feedback.
- Separate built-in MySQL export duration from ordinary query timeouts. Add a persisted 60–86400 second export timeout (default six hours), preserving cancellation and atomic output publication. Runtime settings change only after successful persistence.

## [0.1.24] - 2026-12-21

- Add active-Note search with match counts, reading-mode context highlighting and navigation across retained query results; fix Excel-compatible grid selection copying and success feedback.
- Respect the tray preference without repeated close prompts; identify pending Notes and cells, activate the target tab, and show consistent unsaved indicators in the title bar, tabs and More menu without counting running queries as unsaved.
- Synchronize edited signing parameters back to JSON/URL source, preserve JSON types and URL sections, support quoted signature literals and a custom-constant picker, and copy hash results on double-click.
- Reuse expandable JSON result previews and preserve a collapsed sidebar when activating Notes. Local UI checks use isolated fixtures; real-server and Linux desktop behavior remain subject to platform validation.

## [0.1.23] - 2026-12-11

- Verified locally with 564 passing workspace tests (one ignored); correct shared directory-cache identity so table comments refresh without breaking cross-category search coverage.
- Add local AES/DES utilities with encrypted named parameter profiles, date-grouped adjustable sidebars and confirmed replacement/deletion. Separate URL Signing from Hashing and support typed URL/JSON/form/multipart/CSV extraction, shared HTTP-style CSV column mapping and synchronized source/table updates; preserve existing rows on empty or invalid input and avoid repeated-extraction entity teardown.
- Expand text conversion and formatting with Base64/HTML entities, JSON compaction, TOML/INI and explicit input/output formats. Add independent wrapping preferences and reorganize tool navigation. Improve image URL preview and ordinary-URL QR generation.
- Unify SQL table completion into one row per table with comments and action hints, Tab name insertion and context-guarded Enter SELECT generation using underscore/camel-case aliases. Read table comments into refreshed directory caches instead of retaining name-only snapshots.
- Keep SQL cell controls visible and preserve statement/result boundaries and query metadata across multiline and batch workflows. Validation uses isolated fixtures; real business servers and physical multi-monitor behavior are not claimed as verified.

## [0.1.22] - 2026-12-09

- Expand the HTTP request workbench with a nested saved-request library, Apifox imports, environment variables, typed bulk editing, request signing, and history grouped by date and endpoint.
- Show the actual request in a read-only view and support expandable, copyable JSON response previews. Keep the library tabs at the top, reuse the saved group on subsequent saves, and place the request body clear action in its toolbar.
- Support multiple saved signing keys with remarks in Hash & Signature and the HTTP request tool.

## [0.1.21] - 2026-12-08

- Add batch password and identifier generators. Both default to ten results. Passwords support character groups and special-character exclusions. UUIDs support both cases and formats with or without hyphens, and the generator also supports MongoDB ObjectIDs.
- Add URL signing to the hash tool. Build rules by selecting parameters in order from the query and fragment, store the signing key with Windows DPAPI, and compare the digest with the URL's Sign value.
- Give all twelve tools distinct icons. Include the text processing tools, hourly update checks, and Windows sign-in startup options prepared for the previous release candidate.

## [0.1.20] - 2026-12-08

- Check for stable updates hourly while the application is running, including in the Windows notification area. Show update reminders in the lower-right corner or through Windows notifications. Limit automatic reminders to three per version, with at least 24 hours between reminders and options to snooze or skip.
- Select startup at Windows sign-in by default for new installations. Upgrades retain the existing choice.
- Add Text Processing as the first tool, with side-by-side live results for URL and form encoding, JSON string escaping, line operations, and case conversions. Put the separator beside Paste and share conversion commands with the Text Compare context menu.

## [0.1.19] - 2026-12-07

- Improve tool layouts and tab navigation. Add side-by-side and inline text comparison, simultaneous hash results, JSON formatting options, and a collapsible JSON preview with node copying and text selection.
- Add Pomelo Cron syntax, example expressions and field presets. Show the source image alongside QR decoding results.
- Decode supported WeChat Mini Program codes locally and show their raw payload. Accept Windows clipboard images directly and improve recognition of scaled screenshots and screenshots with extra margins. Douyin round codes are identified by their visual pattern.

## [0.1.18] - 2026-12-05

- Verified locally with 534 passing workspace tests (one ignored), Clippy and isolated Windows tool interactions, including native bitmap clipboard QR decoding and two-way date/time conversion. HTTP checks use localhost protocol fixtures; business APIs, physical multi-monitor behavior and real-server database synchronization remain outside this validation.
- Add a compact tool sidebar with searchable, left-aligned entries; inline-highlighted text comparison, JWT decoding, local date/time conversion, hash/HMAC calculation, JSON formatting, Cron parsing, Base64 images and QR generation/decoding. Share Markdown screenshot clipboard support and normalize native bitmaps to PNG in the background before decoding. Keep tool errors concise without extra details actions.
- Add an HTTP request workbench with URL/Params synchronization, common-header suggestions, explicit cookies, typed multipart fields, automatic Content-Type, resizable request/response/history panes, encrypted explicitly saved requests and redacted actual-request summaries. Keep writes confirmed, responses bounded, redirects/retries disabled and request contents out of operation logs.
- Simplify database-to-database synchronization with compact strategy presets, optional independent data samples, collapsed object groups, per-table primary-key eligibility checks and scrollable confirmations with visible actions. Preserve reviewed structural changes and explicit data-strategy selection.
- Add Markdown preview code copying, Windows webpage-table paste and selected-text JSON-string/URL clipboard conversions. Preserve original tab icons in group member lists and collapse newly created or joined groups.

## [0.1.17] - 2026-12-03

- Verified with 515 passing workspace tests (one ignored), Clippy and isolated Windows UI checks. Stabilize the localhost ClickHouse HTTP fixture by explicitly using blocking accepted sockets on Windows; no production transport retry behavior changes.

- Preserve column types/comments for mapped JOIN and aliased query columns and each script rowset without enabling unsafe editing. Clear obsolete single-query errors when running a batch; retain semicolon-aware multi-line parsing. Show full cell content in an adjustable right pane while keeping the result table visible.

- Keep the active page visible beside a collapsed group, show icon/title member lists on hover or right-click, and use contrast-safe group labels with a compact color palette. Restored object tabs load once when activated; Note SQL is not automatically executed.

- Replace automatic tab categories with explicitly created inline tab groups: create/join or group the current pane by type, customize names/colors, collapse without closing pages, and ungroup while restoring original order. Persist groups with the workspace layout.

## [0.1.16] - 2026-12-03

- Verified with 513 passing workspace tests (one ignored), Clippy, isolated Redis 5.0 protocol checks and Windows native-window value/TTL edits, guarded deletion and conflict details. Real Redis clusters, business servers and end-to-end upgrade installation remain unverified.

- Show Redis type/TTL attributes in Note results and per-Key TTL for MGET. Gate confirmed value/member/expiry edits by Note mode and whole-Key deletion by Admin; use original-value, expiry-deadline and bounded content snapshots, reject stale writes, and keep the result toolbar scrollable in narrow panes.

- Automatically group crowded center tabs by Notes, Data/Redis Keys and Structure/ER/Indexes with collapsible category headers and guarded group closing. Keep the current page separate in the overflow menu and browse/search other pages by category.

- Add day-aware Redis TTL display and confirmed expiry editing with common presets. Enable bounded read-only Redis commands in Note cells, typed Key query generation, cursor/range paging and safe binary display.

- Skip setup language and wizard choices during managed Windows upgrades; retain prior installation settings for manually confirmed upgrades. Refresh release metadata when opening updates, before downloads and before installation, with an explicit choice when a downloaded package has been superseded.

## [0.1.15] - 2026-12-03

- Verified with 510 passing workspace tests, Clippy, isolated MySQL 8.0 transfers without external clients, and Windows native-window schema preview/authorization/execution and redacted error details. Complex primary/unique/foreign-key migrations and real business servers remain outside this validation.

- Unify native modern-MySQL preflight, SQL-file import, connection transfer and new-database copy. Add create-missing / reviewed schema synchronization / confirmed selected-table rebuild policies with frozen schema checks, staged source data and transactional InnoDB writes; stop unsupported dependencies and preserve redacted parent messages in copied error details.

## [0.1.14] - 2026-12-02

- Consolidate the legacy MySQL compatibility entry under the MySQL driver details instead of a duplicate settings button. Internal export/import roundtrips, explicit external-client export and cancellation/rejection were verified on an isolated MySQL 8.0 instance; Windows UI, redacted error-detail dialogs and client preference persistence were checked. Non-InnoDB data, spatial columns and selected views/routines/triggers/events require external export. Physical multi-monitor/DPI behavior, real upgrade installation and business servers remain unverified.

- Add an internal MySQL ordinary-table SQL exporter with a consistent InnoDB snapshot, encoded literals, generated-column omission, cancellation, timeout and non-overwriting atomic publication. MySQL driver details can retain multiple external client directories and a default, or explicitly use internal export; official 8.0/8.4 download links require manual ZIP extraction and validation. Transfer failures expose copyable redacted details.

- Reveal the current tab on active-content clicks and edit/run shortcuts. Group the overflow menu into Current page / Opened pages, add category-based closing, and allow supported tabs to be dragged outside into a shared-session window; closing the detached window returns it to the main window.

- Keep the selected tab visible after selection, restoration, reordering and viewport resizing using visible-tab indices and minimal scrolling; preserve manual tab-bar scrolling until the next selection/layout change.

- Confirmed Windows in-app upgrades retain the installation directory and run with progress-only setup instead of repeated wizard pages; restart remains optional. Check stable updates at startup and every four hours while running, with a lightweight 30-minute scheduler and existing skip/download safeguards.

## [0.1.13] - 2026-12-01

- Unify Redis logical-database navigation in both sidebar layouts, hide confirmed empty databases by default, and isolate each database's keys, filter and SCAN cursor. Sort colon-separated folders before leaf keys, retain full-key tooltips, and load more on scroll with bounded caches.
- Share typed Redis Key creation with optional TTL shortcuts across the tree and value pages. Route hash/zset double-click, F2 and context editing to field/member-aware operations; preserve TTL, reject stale writes and avoid accidental string creation. Directory deletion freezes a bounded SCAN list and requires confirmation before batched UNLINK; no automatic retry or rollback.
- Add resizable Markdown editor/preview panes with independent preview overflow scrolling, Excel selection-to-Markdown tables, image-file paste and Windows screenshot clipboard support including DIB/PNG paths. Keep images in relative, bounded note assets with view/copy and save-as/archive attachment copying.
- Add Excel-compatible grid selection copying with column headers for whole-page selection, and a full-width draggable SQL editor/result separator.
- Verified on Windows with isolated Redis 5.0, native-window interactions and workspace tests. Redis cluster behavior, real MySQL export authentication and external database servers are not fully validated; routine/dynamic SQL attachment execution still requires native whole-file import.

- Modern MySQL export-client discovery avoids legacy tools and exposes allowlisted authentication-plugin diagnostics; real-server export remains unverified.

- Preserve bounded-result failure categories and improve native-client authentication/charset diagnostics without exposing remote errors. Add offline SQL support inspection and direct oversized statements to native whole-file import.
- Share the top-level connection/object/program filter between split and merged sidebars. Object filtering stays inside connected cached database scopes; keep database-name filters as separate on-demand tree controls.
- Add separate windows for idle Notes, relational table data and ER/card tabs. Reuse original panel entities and sessions; closing returns the tab to the main window. Operations/dialogs block transfers. Direct tab drag-out, unsupported editor types and detached-window position restoration are not implemented.

## [0.1.12] - 2026-11-27

- Add database-wide ER cards with visible-range metadata loading, a compact masonry layout, shared single-table styling, 15-row internal field scrolling and persisted manual widths. Preserve primary-key separators and complete hover details; relation lines and foreign-key-only filtering remain unavailable.

- Default Note groups and the initial right tool panel to collapsed, align split-sidebar database filters, and display ER columns in a structured table card with right-aligned table comments.
- Keep disconnected database nodes collapsed, place database filter/refresh actions on the database category, add database context actions, and connect explicitly when loading a restored tab.
- Support dropping SQL files into native import and opening native whole-file import from Note attachments. Preserve one-session execution without automatic reconnect or error skipping; reject downgrade imports with known source-version headers.
- Preserve compound MySQL routine bodies in bounded attachment indexes and support SHOW INDEX WHERE predicates. Note per-statement routine/dynamic SQL execution remains restricted; use native whole-file import.
- Add an optional local low-memory Windows packaging mode. Real MySQL 5.7 import and the latest UI interactions remain unverified.

## [0.1.11] - 2026-11-25

- Add guarded single-row MyISAM updates with original-value predicates, explicit confirmation and no rollback or automatic retry. Fix MySQL 5.7 native-client TLS parameter selection. Real MyISAM server writes remain unverified.

- Enable confirmed InnoDB grid edits in raw GBK mode with per-column GBK hex encoding, decoded original-row locking checks and rollback; arbitrary SQL writes/scripts remain blocked. Align card remarks to the right.

- Bind split-sidebar filtering to the current connection database names and shared include/exclude rules. Compact table cards into two rows with ellipsized remarks, primary keys and optional numeric next-auto-increment snapshots.

- Preserve full data-header type markers and readable minimum widths, improve SQL query entry and generated aliases, tolerate spaced/legacy InnoDB engine options, and compare Chinese LIKE against confirmed latin1/GBK-byte fields only in explicit read-only raw-GBK mode.

- Rename table-card browsing to View tables, add responsive columns and shared table context menus, and load bounded visible-card metadata lazily. MySQL auto-increment values are next-value snapshots, not MAX(id).

- Replace the split sidebar database picker with an all-visible-databases tree and sticky database headers; connect only on explicit expansion, show per-node loading, and reuse name-first paged catalogs with lazy details.

- Keep the merged database tree hierarchy and pin the viewport connection header while scrolling; the next connection/project pushes it away, with scoped context actions and click-to-locate.

- Add scoped Note creation from connection/database context menus and filterable, virtualized table-card tabs from Tables categories in both sidebar layouts. Opening a Note does not execute SQL.

- Preserve safe MySQL Note error categories for columns, permissions, collations and result decoding; distinguish read-only failures from uncertain writes.

## [0.1.10] - 2026-11-19

- Add four built-in light styles, defaulting to Celadon White, and preserve the chosen light palette across dark/light switching. Hide unloaded-count placeholders in database object trees.
- Release reconstructible reading and result-display caches after a Note stays in the background for 20 minutes, preserving editors, undo history, original results and pending changes. Add opt-in bounded object-lifetime diagnostics.
- Add manual SQL source-file reload with immutable snapshots and retained previews on failure. Changed content resets session-only skip selections; reload never executes SQL.
- Replace SQL-file statement pagination with bounded scroll loading and per-statement execution selection shared by preflight, batch authorization and execution. Add full SQL viewing with line numbers, search, wrapping and complete-source copy, and fix clipped long previews.
- Windows isolated UI and protocol tests cover script scrolling, previewing and reload; these checks do not constitute Linux desktop or real external database acceptance.

## [0.1.9] - 2026-11-13

- Share column-copy actions across merged-tree and two-pane database object lists.

- Add clipped column-name copy menus and harden editor deletion at a leading CRLF boundary. The reported Markdown crash still requires its original reproduction.

- Resume Note database-list refresh after its single automatic connection attempt; stop pending refresh on menu close or target change.

- Refresh the connected Note database selector on opening while retaining cached choices and search, with visible refresh progress.

- Add a disabled-by-default current-user launch-at-login switch in General settings for Windows and Linux.

## [0.1.8] - 2026-11-10

- Let result headers ellipsize independently of content-based widths, keep narrow numeric columns compact, and fit full names/content by double-clicking a resize boundary.

- Compact completion into measured name/type/comment columns with horizontal scrolling only on overflow; load missing connected-target metadata once with inline progress, and refresh sampled result widths while preserving explicit user sizes.

- Enable identifier-aware double-click selection in read-only DDL, and show all cached matching columns (up to 1024) with full names and two-axis scrolling.

- Bound the right table-definition viewport to its available height, refresh the table grid when leaving DDL mode, and fetch missing column metadata instead of rendering an empty structure grid.

- Recover stale Note records with retry, original-file relocation and confirmed record-only removal; preserve open drafts and damaged files, distinguish missing/inaccessible paths and prevent removed records from being automatically rediscovered.

## [0.1.7] - 2026-11-05

- Create a new Note from a project context menu and persist the clicked project before the first file save.

- Unify Note names with file stems and merge rename actions; keep existing files intact until normal save. Compact center tabs from measured pane width, emphasize active selection, and add in-place context-menu ordering with preserved focus and persisted order.

- Generate account/endpoint connection names with numeric collision suffixes, include usernames in selector details, validate duplicate saved names, and copy password-free connection URLs from connection menus.

- Add shared MySQL Note DBA diagnostics and bounded maintenance commands, SHOW WHERE filters, derived SQL-file index refresh, in-cell SQL failure locations without duplicate error toasts, and Ctrl+/ line-comment toggling. Server versions and privileges still apply; destructive reset/purge and arbitrary commands remain unsupported.

## [0.1.6] - 2026-11-03

- Unify Note cell action alignment across reading, editing and collapsed states. Show secondary actions as a complete group when space permits, overflow them together on narrow views, and prevent long collapsed summaries from overlapping controls.
- Replace the fixed bottom creation bar with four direct document-end actions shown on hover or keyboard focus. Keep Top navigation in a separate lane and retain its state across window maximization and restoration.
- Control SQL permissions through Read only, Read/write and DBA modes instead of per-command checkboxes. Preserve connection/server restrictions; use one frozen-target confirmation for risky Note statements and one confirmation for each frozen script batch, without repeated mode authorization.
- Move SQL table/column completion and formatting into the editor context menu while retaining standard clipboard actions. Keep execution and execution-plan controls visible ahead of secondary actions.
- Validate the Windows layouts in isolated light/dark windows and run workspace tests. Live external-server permissions and Linux desktop behavior are not inferred from these local checks; platform release packages are verified separately by CI.

## [0.1.5] - 2026-10-27

- Unify database difference filters and table/DDL views, deduplicate index/constraint representations, recover supported MySQL synchronization statements from individual DDL components and ordered index metadata, and add a two-step index field designer with generated names and optional database qualification.

- Link index row selection to fresh details and exact context-menu filtering; search all open center tabs with compact ellipsized titles; show attribute-level schema differences and add/modify/remove status, ignoring column order by default.

- Classify database differences by fields, column order, indexes/constraints and table properties, expose optional order ignoring and separate data-sample results; explain permissions and distinguish stored grant scopes; show composite indexes once with ordered column details and guarded context-menu SQL drafts.

- Simplify comparison controls and virtual table/field navigation, page large catalogs with progress and partial previews, add routed index SQL-draft management, expose DDL overflow scrollbars and improve new Note file names.

- Deduplicate generated USE across unchanged Note export scopes, restore after authored/uncertain switches, and select a connection explicitly for mixed-connection Notes with excluded-cell counts and a connection header.

- Separate Note display-title editing from file renaming and Save as; add previewed, scope-aware SQL export, staged MySQL database-wide grants and on-demand users/roles in both database navigation layouts.

- Share previewed MySQL dump adaptation between connection and Note SQL-file imports; add new-database restore, duplicate/definer handling, whole-database structure/data-sample comparison, comment/difference filters, selected-table synchronization drafts and no-overwrite SQL save.

- Add native ClickHouse DBA statement classification and SQL-file/Note execution, isolated HTTP sessions, compact mutation submission status, and streaming SQL/data/Native-bundle transfers with explicit targets and payload verification. Server compatibility remains version-dependent; localhost contract tests are not real-server acceptance.

## [0.1.4] - 2026-10-23

- Existing installed versions need one manual installation of v0.1.4 to acquire the new helper; this release cannot repair the updater already running in an older executable. Portable editions continue to use manual replacement. No automatic SQL execution or forced shutdown of other instances.

- Reuse the application logo in the update helper and on the left of Windows installer pages, with checked-in multi-DPI wizard artwork.

- Use a standalone Windows update helper outside the installation folder; accept full/minimal installer identities, show real download/verification progress, wait for processes and instances, and optionally reopen only after successful installation. Keep installation progress in the standard installer.

## [0.1.3] - 2026-10-23

- Unify editable SQL and script cells as SQL Query: execute complete selections or whole cells, show multiple named result tabs, and keep execution status on one line with expandable details. Read-only queries run directly; risky batches retain frozen-target authorization.
- Add managed SQL File cells with connection/database controls, guarded file replacement, preview and compact results. Import SQL File uses the same flow.
- Improve native SQL input and caret movement through bounded layout caching, visible-line rendering and background highlighting. Completion uses bounded cached metadata and cannot execute SQL.
- Anchor T and Col suggestions at the caret. Resolve aliases throughout a statement, load missing metadata in place without dismissing suggestions, show table comments and column types/comments, and offer context-aware table-name or SELECT insertion.
- Add offline function descriptions, parameters, examples and editable call templates with existing-argument protection. Reuse column-header key, text, numeric and date markers.
- Fix selection-first DDL targeting for quoted/qualified table names and SQL in multi-statement cells. Offer line-tagged candidates, explicit unresolved selection and retry; discard stale requests.
- Keep Notes in both panes for same-document comparison, with independent scrolling. Add searchable project-aware open-note lists, connection-aware titles and dated filenames; compact toolbars, bottom Top action, Markdown clearing and multiline task creation with undo.
- Improve split/merged database navigation with persistent per-connection database rules, scoped cached filtering, expandable database/user branches, progressive loading and explicit refresh. Object searches stay inside displayed, expanded databases and never implicitly connect servers.
- Add MySQL user creation and direct privilege inspection/editing in central three-pane tabs, with staged drafts, SQL previews and explicit authorization.
- Improve bounded, paged object browsing, lazy columns and MySQL name-first metadata loading. Preserve original grid values, custom widths, result edits and independent sessions.
- Share compact seven-column table designers across center/right panels, with searchable driver-specific types, guarded SQL previews and separate execution confirmation. Add field-grid structure comparison and copy-only synchronization drafts.
- Add center-tab reordering, horizontal panes and restore controls; improve ER comments, read-only data/DDL comparisons and typed WHERE generation.
- Add opt-in read-only MySQL legacy raw-GBK compatibility, preserving binary values and guarded metadata decoding.
- Add hash-pinned managed Codex installation, offline archives and explicit sign-in without automatic inference.
- Stabilize Windows native driver contract fixtures when HTTP requests arrive after connection acceptance.
- Include the patched GPUI Component source in Windows and Linux source archives. Windows packages remain unsigned; native Windows/isolated SQLite verification does not establish Linux or live external-server acceptance.

## [0.1.2] - 2026-10-16

- Verify and cache official Oracle/Db2 clients before release compilation; retry transient downloads and report actionable component-specific failures.

- Support independent MongoDB authSource and target-scoped connection tests without requiring admin database listing; classify authentication, permissions and connection failures.

- Add Rust driver component download/offline import, dependency probes and persisted per-driver enable switches; generate full/minimal distributions and reusable offline component archives with a pinned Oracle client.

- Replace empty script write-result grids with bounded execution details, cumulative affected-row statistics, preserved query results and on-demand table structure previews.

- Add IF NOT EXISTS to ordinary table DDL in SQL file exports while preserving quoted data, comments and routine bodies.

- Add managed SQL file path copying and persistent execution failure positions with stage/completion details and frozen-source navigation.

- Replace repeated script authorization dialogs with one frozen-script preview, risk summary, bounded source browsing and explicit authorize-and-execute action.

- Explain missing script permissions with command categories and source positions, plus locate/settings actions; remove misleading metadata-query wording.

- Fix modern MySQL database refresh losing the full visible database list when a default database is configured.

- Integrate issue navigation into the script execution toolbar and support guarded MySQL ENABLE/DISABLE KEYS, including executable version comments and automatic index upgrades.

- Add unsupported-statement filtering/navigation, six statements per page, an explicit list scrollbar and a selected-source copy icon.

- Extend MySQL Note scripts with controlled dump headers/footers, explicit database matching, preauthorization, schema fingerprints and session cleanup; explain disabled execution through hover tips.

- Add Note SQL import with managed script attachments, a virtual paged statement list, bounded previews, sequential execution and per-write confirmation.
- Replace six Python build/release/diagnostic scripts with native Rust developer tools; keep active GUI and asset maintenance checks.

- Fix MySQL database detection for binary-flagged UTF-8 metadata; report incomplete lists as warnings and preserve safe server error categories. Allow bounded Note SHOW DATABASES/SCHEMAS and literal LIKE filters for metadata diagnostics, subject to existing command permissions.

- Add startup/manual stable-release checks, persistent upgrade prompts, version skipping and cancellable in-app downloads with SHA256 verification.
- Windows installer builds save pending Notes/settings before exiting and launching a separately verified installer; staged edits, connection drafts and active database/Note operations block installation. Portable Windows/Linux updates remain manual.

- Add local, bounded connection URL preview and editable batch drafts with masked credentials; move MongoDB authentication-source overrides to Advanced and show concrete component compatibility differences.

- Add typed MongoDB field grids, a virtual linked EJSON tree, node copy/fold menus and confirmed optimistic document edits/clones. Preserve read-only defaults and advance native driver protocol to 3.
- Defer shared grid column resizing until drop, add numeric/fit/reset width actions, and persist widths separately from document data.

- Simplify driver settings with enable switches, per-driver prerequisite details and a collapsed unavailable section; remove the chat-specific settings footer. Add connection URL help and MySQL TCP DSN compatibility with explicit client-option notices.

- Add read-only generic ODBC connections, stable driver status columns, consistent Access/Db2 detection, and official offline Windows Db2 CLI materials. Generate network connection names as database@host-suffix; require worker protocol 4.

- Support script-only MySQL DROP TRIGGER with opt-in permission, batch authorization, target/metadata rechecks and index refresh.

- Support script-only isolation levels, bounded user-variable assignment and SELECT INTO (including explicitly authorized FOR UPDATE).

- Preserve sanitized server errors for script session/trigger/variable statements; show the actual DROP TRIGGER command despite leading comments.

- Unify connection picker identities; add Note-local access ceilings, script comment/source previews, frozen-request checks and explicit sanitized MySQL diagnostics.

- Separate connection and execution timeouts with a backward-compatible 300-second operation default; format elapsed UI values adaptively and restrict Note DELETE to DBA. External component protocol 5 propagates operation deadlines.

- Add global timeout defaults with connection inheritance and preserved overrides; add scoped, actionable Note permission guidance without automatic SQL replay.

## [0.1.1] - 2026-10-13

- Allow modern MySQL 8.x and 9.x version families, including 8.4.5, without claiming real-server acceptance for every release.

- Publish the Windows installer and a separate source-material ZIP; exclude application and MySQL source archives from the portable ZIP.

## [0.1.0] - 2026-10-12

First public release of TurboDBNote for Windows and Linux x64.

### Added

- Native SQL notebook with independent `.note` files, recovery, projects, recent files and 600ms autosave.
- SQL cells for MySQL/PostgreSQL/SQLite, paged result grids, execution summaries, affected-row counts and guarded write confirmation.
- Markdown editing with icon/tooltip formatting tools and native undo; task checklists with assignees, deadlines, completion and local reminders.
- 16 database driver types covering SQL, analytics, NoSQL and local files; external adapters provide connection, object browsing and bounded read-only previews.
- Database object browsing, table/schema inspectors, filtering, sorting, staged edits, readable INSERT/UPDATE copy and JSON views.
- Database creation, supported-driver transfers/import/export, object selection, best-effort permission checks, character sets and MySQL collations.
- Codex and Claude Code CLI chat, independent settings/history, streaming output, stop controls and explicit SQL authorization.
- English/Simplified Chinese, themes, font previews, persistent settings and bounded structured operation logs.
- Windows tray hosting with remembered close behavior, Open/Exit and pending-save protection; Windows current-user encrypted connection passwords and bundled legacy MySQL components.
- Automated Windows portable ZIP and Linux tar.gz releases, SHA256 checksums and reusable release preparation. Windows installer and matching symbols are retained as workflow artifacts.

### Platform requirements and limits

- Windows 10 1809+ / Windows 11 x64. Windows binaries are unsigned.
- Linux x64 archive targets Ubuntu 22.04 / glibc 2.35 or newer; a working X11/Wayland session, Vulkan, fontconfig, libxkbcommon and unixODBC are required. See the included dependency inventory.
- Linux passwords remain in session memory; Windows DPAPI, tray hosting, integrated SQL Server authentication and bundled legacy MySQL DLL are Windows-only.
- External adapters do not enable arbitrary Note SQL, writes or transfers; Access/DB2/Oracle need the corresponding native provider. Doris is read-only. Redis cluster browsing is limited to the connected node.
- Task reminders apply only while the application is running and the note is open. AI requires a separately installed/authenticated CLI. Automatic updates are not included.
- CI includes isolated protocol and GUI startup checks. These are not full real-server acceptance for every database, or full desktop/GPU/Wayland acceptance for Linux. Native crash-report delivery is not verified.
