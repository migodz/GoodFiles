// Generated from crates/contracts by `pnpm contracts`. Do not edit.

export type Accessibility = { reduceMotion: boolean, highContrast: boolean, };

export type ActionDone = { 
/**
 * The drive that `mount` created.
 */
drive: string | null, };

/**
 * Every value from -1 to 1; 0 leaves the picture unchanged. A negative `denoise` counts as 0.
 */
export type Adjustments = { exposure: number, contrast: number, highlights: number, shadows: number, whites: number, blacks: number, temperature: number, tint: number, vibrance: number, saturation: number, sharpen: number, denoise: number, };

export type AiProgress = { task: TaskId, update: AiUpdate, };

export type AiRequest = { "kind": "rename", items: Array<ItemRef>, instruction: string, } | { "kind": "organise", folder: string, instruction: string, } | { "kind": "find", description: string, within: string | null, } | { "kind": "summarise", item: ItemRef, } | { "kind": "suggestTags", items: Array<ItemRef>, };

export type AiStatus = { enabled: boolean, 
/**
 * Name of the model that answers now; `null` when none is set up.
 */
activeModel: string | null, local: LocalModel, cloudConfigured: boolean, };

export type AiTask = { task: TaskId, };

export type AiUpdate = { "kind": "reading", done: number, total: number, } | { "kind": "plan", plan: ChangePlan, } | { "kind": "found", groups: Array<FoundGroup>, } | { "kind": "summary", text: string, points: Array<SummaryPoint>, } | { "kind": "done" } | { "kind": "failed", error: ErrorInfo, };

export type AppInfo = { version: string, 
/**
 * Resolved interface language, a BCP 47 tag.
 */
locale: string, theme: ResolvedTheme, accessibility: Accessibility, };

export type ApplyImageEdit = { items: Array<EditItem>, change: EditChange, mode: SaveMode, };

/**
 * The user's decision on a plan: which changes to make, with any names they corrected.
 */
export type ApplyPlan = { plan: string, changes: Array<ProposedChange>, };

export type ArchiveEntries = { 
/**
 * Folders first, then by name.
 */
entries: Array<ArchiveEntry>, 
/**
 * Number of entries of this folder.
 */
total: number, };

export type ArchiveEntry = { 
/**
 * Inside the archive, with `/` between folders, as `ops` takes it for extracting. Entries
 * that would end up outside the folder they are extracted to are left out, and so are
 * links. Of several with the same path, the last one counts.
 */
path: string, 
/**
 * Number of files and folders directly inside; `null` for a file.
 */
items: number | null, 
/**
 * Once extracted, for a folder with everything inside.
 */
bytes: number, modifiedMs: number | null, 
/**
 * Address of a picture, which is extracted only when the address is requested. `null` for
 * other files, those above 64 MB and encrypted ones.
 */
url: string | null, };

/**
 * The contents of one folder inside an archive.
 */
export type ArchiveQuery = { item: ItemRef, version: string, 
/**
 * With `/` between folders; empty for the archive itself.
 */
folder: string, 
/**
 * Number of entries to pass over.
 */
offset: number, 
/**
 * At most 200 are returned.
 */
limit: number, 
/**
 * Only for names that are encrypted.
 */
password: Secret | null, request: number, };

/**
 * Part of a page, relative to its width and height.
 */
export type Area = { x: number, y: number, width: number, height: number, };

export type AssignTags = { paths: Array<string>, add: Array<string>, remove: Array<string>, };

/**
 * Starts a system drag with the pointer button that is pressed now. Answered when it ends.
 * GoodFiles windows get `shell.dragOver` for it like for any other drag.
 */
export type BeginDrag = { items: Array<ItemRef>, allowed: Array<TransferEffect>, };

export type Block = { "type": "heading", 
/**
 * 1 to 6.
 */
level: number, text: Array<Span>, } | { "type": "paragraph", text: Array<Span>, } | { "type": "listItem", 
/**
 * Depth, from 0.
 */
level: number, 
/**
 * Number as it is shown, such as `2.`; `null` for a bullet.
 */
number: string | null, 
/**
 * `null` when it is not a task.
 */
done: boolean | null, text: Array<Span>, } | { "type": "quote", text: Array<Span>, } | { "type": "code", text: string, language: string | null, } | { "type": "tableRow", 
/**
 * It begins a table.
 */
first: boolean, header: boolean, 
/**
 * Cells, at most 50.
 */
cells: Array<Array<Span>>, } | { "type": "picture", visual: VisualInfo, description: string, } | { "type": "rule" } | { "type": "page", number: number, };

/**
 * Applications that have at least one of the paths open.
 */
export type Blockers = { apps: Array<BlockingApp>, };

export type BlockersParams = { paths: Array<string>, };

export type BlockingApp = { name: string, processId: number, };

export type Breadcrumb = { label: string, path: string, };

export type CacheInfo = { bytes: number, limitBytes: number, };

export type ChangeKind = { "kind": "rename", newName: string, } | { "kind": "move", target: string, } | { "kind": "createFolder" } | { "kind": "addTags", tags: Array<string>, };

export type ChangePlan = { id: string, model: string, changes: Array<ProposedChange>, };

export type ChangeTarget = { task: TaskId, 
/**
 * The new folder, or the new path of an archive that is written.
 */
target: string, };

export type CharacterReading = { character: string, 
/**
 * Where it is in the name.
 */
range: TextRange, 
/**
 * The reading that was meant, with its tone, such as `xiàng`. Of several that are spelled
 * alike, the usual one.
 */
pinyin: string, 
/**
 * The letters of `pinyin` that were typed, or that the letters typed stand for. Empty
 * when another character of the same sound was typed.
 */
highlights: Array<TextRange>, };

/**
 * Checks new names without changing anything, as they are when all of the changes are made:
 * items can exchange their names, and a name is taken when another item of the folder keeps it
 * or gets it as well. Each item is judged in its own folder, along with the items there that are
 * not in the request.
 */
export type CheckRename = { changes: Array<RenameChange>, };

/**
 * Looks for conflicts of a copy or move without starting it.
 */
export type CheckTarget = { items: Array<ItemRef>, 
/**
 * A folder. Nothing is taken in one that does not exist yet.
 */
target: string, };

export type ChecksumAlgorithm = "md5" | "sha1" | "sha256" | "sha512";

/**
 * Results of a `Checksum` operation, sent in groups while it runs.
 */
export type Checksums = { task: TaskId, algorithm: ChecksumAlgorithm, items: Array<FileChecksum>, };

export type ChineseCollation = "pinyin" | "stroke";

export type ClearRecentParams = { 
/**
 * Only what was used last at this time or later. Without it, everything.
 */
sinceMs?: number, };

export type ClipboardContent = "image" | "text" | "files";

export type ClipboardFiles = { 
/**
 * Changes with every new content, whichever application it comes from.
 */
version: number, 
/**
 * Empty when the clipboard holds no files.
 */
paths: Array<string>, 
/**
 * `move` after "cut"; those items are drawn faded.
 */
effect: TransferEffect, 
/**
 * What else there is to paste when `paths` is empty.
 */
content: ClipboardContent | null, };

export type ClipboardText = { text: string, };

/**
 * The key goes straight to Windows Credential Manager and is never sent back.
 */
export type CloudCredentials = { provider: string, model: string, baseUrl: string | null, apiKey: string, };

export type CompressionLevel = "store" | "fast" | "normal" | "best";

/**
 * The name of an item is taken at the target.
 *
 * Before anything is written, all chosen items are compared with the target; for `Extract`, what
 * lies outermost in the archives. When that finds conflicts, the operation waits in
 * `needsDecision`, with `OperationStatus::has_changes` still `false`, until all of them are
 * decided. Only operations of MCP clients, which no window began, do not wait: they do the other
 * items first.
 *
 * Conflicts that come up later, inside of folders that are united or because a file has
 * appeared meanwhile, do not stop the other items either.
 */
export type Conflict = { 
/**
 * No decision outlives a change of the files. When one of the two is changed before the
 * decision is carried out, however late that is, nothing is replaced and the conflict comes
 * back with another `id` and the new facts. Only a decision for that `id` settles it:
 * neither the former one nor `ResolveConflicts::rest` nor `on_conflict` does. A folder has
 * changed when another item has its name, whatever happened to its contents.
 *
 * When the existing item is gone, so is the conflict, and the name is free, except that an
 * item for which `skip` was chosen stays where it is. Should something else take the name
 * after all, that is a changed file as above. An incoming item that is gone fails with
 * `notFound`.
 */
id: number, incoming: FileFacts, existing: FileFacts, 
/**
 * Whether both files have the same content; `null` as long as that is not known, and for
 * folders.
 */
identical: boolean | null, 
/**
 * Whether the recycle bin takes the existing item when `replace` or `keepNewer` replaces it,
 * so that undo can bring it back. `false` where there is no bin, as on network locations,
 * where it is switched off, where its limit is not known, and when the item is too big for
 * it. The user has to be told before one of the two can be chosen. For a folder, neither can
 * be offered then.
 *
 * When it is `true` and the bin refuses the item nevertheless, also because of what the
 * operation has put there before, nothing is replaced, and the incoming item fails with
 * `noRecycleBin`.
 */
replacedIsKept: boolean, 
/**
 * Name that the incoming item gets with `keepBoth`, a different one for each open conflict.
 * It gets another one only if this one is taken before the decision is carried out.
 */
keepBothName: string, };

export type ConflictDecision = { conflict: number, resolution: Resolution, };

/**
 * Saves copies of the files as they are, with their edits, beside them and under names that are
 * free. Never replaces a file.
 */
export type ConvertImages = { items: Array<ItemRef>, format: ImageFormat, 
/**
 * 1 to 100, for `jpeg`.
 */
quality: number, 
/**
 * Camera, date and place.
 */
keepMetadata: boolean, };

export type Crop = { x: number, y: number, width: number, height: number, };

export type DateRange = "future" | "today" | "yesterday" | "thisWeek" | "lastWeek" | "thisMonth" | "lastMonth" | "thisYear" | "earlier" | "unknown";

/**
 * Each item is changed completely or not at all.
 */
export type DetailFailures = { failures: Array<ErrorInfo>, };

export type DetailField = "title" | "subject" | "authors" | "keywords" | "comments" | "copyright" | "rating";

export type Difference = { 
/**
 * Below both folders. When a folder is on one side only, its contents are not listed.
 */
path: string, kind: DifferenceKind, left: FileFacts | null, right: FileFacts | null, };

export type DifferenceKind = "onlyLeft" | "onlyRight" | "newerLeft" | "newerRight" | "different";

/**
 * Results of a `Compare` operation, sent in groups while it runs.
 */
export type Differences = { task: TaskId, items: Array<Difference>, };

export type DisconnectDrive = { path: string, 
/**
 * Also while files are open. Without it, the answer is then `inUse`.
 */
force: boolean, };

export type DragEnded = { 
/**
 * `null` when the drag was cancelled.
 */
effect: TransferEffect | null, };

/**
 * Files dragged over the window. Coordinates are CSS pixels; the interface answers with
 * `shell.setDropTarget`.
 */
export type DragOver = { phase: DragPhase, x: number, y: number, 
/**
 * Sent with `enter` and `drop`, empty in between: there can be many.
 */
paths: Array<string>, 
/**
 * What the source permits.
 */
allowed: Array<TransferEffect>, 
/**
 * Content without a path, such as a mail attachment or a picture of a web page. `paths` is
 * empty; after `drop`, `shell.receiveFiles` fetches it.
 */
withoutPaths: boolean, 
/**
 * Dragged with the right button: the interface asks what to do after the drop.
 */
rightButton: boolean, ctrl: boolean, shift: boolean, alt: boolean, };

export type DragPhase = "enter" | "over" | "leave" | "drop";

/**
 * A drive is about to go, because of `shell.eject` or in Windows itself. Modules stop using it
 * before their listener returns: they close files, watches and running reads. The event is
 * never sent from the window thread, so listeners may wait up to a second for that. Transfers
 * go on; they keep the drive in use, and it is not ejected.
 */
export type DriveRemoval = { 
/**
 * Root of the drive, such as `E:\`.
 */
path: string, phase: RemovalPhase, };

export type DropTarget = { 
/**
 * `null` refuses the drop.
 */
effect: TransferEffect | null, 
/**
 * Name of the target. Windows writes it beside the pointer, as in "Copy to Documents".
 */
name: string | null, };

/**
 * What to do with each of the pictures. One that was edited before may have another edit than
 * the next one.
 */
export type EditChange = { "kind": "replace", edit: ImageEdit, } | { "kind": "adjust", adjust: Adjustments, } | { "kind": "turn", quarterTurns: number, flipHorizontal: boolean, flipVertical: boolean, };

/**
 * See [`ImageEdit::crop`].
 */
export type EditFrame = { width: number, height: number, };

export type EditFrameParams = { 
/**
 * Size of the original.
 */
width: number, height: number, edit: ImageEdit, };

export type EditItem = { item: ItemRef, 
/**
 * [`Previewed::version`] when the user has seen the picture large. When the file has
 * changed since, it stays as it is and fails with `changed`.
 */
version: string | null, };

/**
 * Sent to the window that started the task, a few times a second at most, and once at the end.
 */
export type EditProgress = { task: TaskId, done: number, total: number, 
/**
 * Pictures that could not be saved; their files are unchanged. `media.editResults` tells
 * the reasons.
 */
failed: number, 
/**
 * Nothing follows, also after `media.cancelEdit`.
 */
finished: boolean, };

export type EditResult = { 
/**
 * Position in the request, from 0.
 */
item: number, 
/**
 * The files that were written. More than one when several originals were saved as copies.
 */
paths: Array<string>, error: ErrorInfo | null, };

export type EditResults = { 
/**
 * In the order of the request, at most 200.
 */
items: Array<EditResult>, total: number, };

export type EditResultsQuery = { task: TaskId, 
/**
 * Only the pictures that could not be saved.
 */
failed: boolean, 
/**
 * Number of results to pass over.
 */
offset: number, };

/**
 * Values suggested by the "automatic" button.
 */
export type EditSuggestion = { adjust: Adjustments, 
/**
 * 0 when nothing tells what is level.
 */
straighten: number, 
/**
 * Relative to the frame that this `straighten` gives, without perspective, so the two
 * belong together. The best one first.
 */
crops: Array<Crop>, };

export type EditTask = { task: TaskId, };

/**
 * An original that is kept.
 *
 * Replacing a file always keeps what it replaces, with one exception: when the file still is
 * what was last saved here, the original of that is kept already. So nothing that another
 * program wrote is ever lost, and a file may have several originals. The latest one counts,
 * and restoring it brings back the one before.
 *
 * Originals are kept in the data of the application, apart from the cache, and
 * `media.clearCache` leaves them alone. They are looked up by the contents of the file first,
 * so that they also belong to one that was moved, renamed or copied, and then by its path. Many
 * programs save by putting a new file in the place of the old one, which therefore still counts
 * as the same file. A path is only forgotten when the file is known to have been moved or
 * deleted, such as by `ops`. An original that belongs to something else does no harm, since it
 * can then only be restored as a copy.
 */
export type EditedImage = { 
/**
 * What was done to the original. `null` when another program has changed the file since:
 * the next edit then starts from the file as it is, and the original can only be restored
 * as a copy.
 */
edit: ImageEdit | null, 
/**
 * Size of the original, as it is shown. While `edit` is not `null`, `&edit={}` shows it.
 */
width: number, height: number, };

/**
 * Drive, or image file that is mounted.
 */
export type EjectDrive = { path: string, };

export type EjectResult = { ejected: boolean, 
/**
 * What keeps the device in use. Can be empty although it was not ejected: Windows does
 * not always know.
 */
blockers: Array<BlockingApp>, };

/**
 * The empty parameter or result object.
 */
export type Empty = Record<symbol, never>;

/**
 * The system theme, language or accessibility settings changed.
 */
export type EnvironmentChanged = { info: AppInfo, };

export type ErrorCode = "invalidRequest" | "unknownCommand" | "unavailable" | "cancelled" | "internal" | "notFound" | "notAFolder" | "accessDenied" | "alreadyExists" | "inUse" | "invalidName" | "pathTooLong" | "diskFull" | "readOnly" | "offline" | "onlyInCloud" | "unsupported" | "corrupt" | "tooLarge" | "unauthorized" | "passwordRequired" | "verificationFailed" | "noRecycleBin" | "changed" | "superseded" | "rateLimited" | "network";

/**
 * Why a command failed. The interface turns the code into a localised message that states
 * the reason and the next step.
 */
export type ErrorInfo = { code: ErrorCode, 
/**
 * The path the failure is about, when there is one.
 */
path?: string, 
/**
 * Windows error code as HRESULT, such as 0x80070005; shown behind "copy details".
 */
osCode?: number, };

export type EstimateParams = { 
/**
 * Locations that may be indexed.
 */
paths: Array<string>, };

export type Excerpt = { text: string, highlights: Array<TextRange>, page: number | null, };

export type ExtractTextParams = { item: ItemRef, 
/**
 * Chosen by the caller, unique among the extractions that have not been answered; see
 * `media.cancelExtraction`.
 */
extraction: number, };

/**
 * All text of a document, for the content index. `Preview` holds what the interface shows.
 */
export type ExtractedText = { 
/**
 * In reading order, without empty ones. None at all when the document holds only
 * pictures, such as a scan. In a sheet every row is a paragraph, in plain text every
 * line. Those above 16 KB are divided, at white space where there is some.
 */
paragraphs: Array<Paragraph>, 
/**
 * Not the whole text: the document has more than 16 MB of text or 200,000 paragraphs, is
 * damaged further on, or takes longer than 120 seconds.
 */
truncated: boolean, };

export type Extraction = { extraction: number, };

export type Failures = { items: Array<ItemFailure>, };

export type FailuresQuery = { task: TaskId, 
/**
 * Number of failures to pass over.
 */
offset: number, 
/**
 * At most 200 are returned.
 */
limit: number, };

export type Favorite = { path: string, 
/**
 * As in `ItemRecord`.
 */
folder: boolean | null, };

export type Favorites = { 
/**
 * In display order.
 */
items: Array<Favorite>, };

export type FileChecksum = { path: string, 
/**
 * Lower case hexadecimal digits.
 */
value: string, };

/**
 * Information inside a file that can be edited. Texts are empty when there is none.
 */
export type FileDetail = { "field": "title", "value": string } | { "field": "subject", "value": string } | { "field": "authors", "value": Array<string> } | { "field": "keywords", "value": Array<string> } | { "field": "comments", "value": string } | { "field": "copyright", "value": string } | { "field": "rating", "value": number };

export type FileDetails = { 
/**
 * Only what can be edited in every item. Empty when nothing can.
 */
details: Array<FileDetail>, 
/**
 * Fields in which the items differ; `details` has the value of the first one.
 */
mixed: Array<DetailField>, };

export type FileFacts = { path: string, kind: FileKind, 
/**
 * `null` for folders.
 */
size: number | null, modifiedMs: number, };

/**
 * Broad file type. Decides the icon, the preview and the default layout.
 */
export type FileKind = "folder" | "other" | "image" | "video" | "audio" | "document" | "spreadsheet" | "presentation" | "pdf" | "text" | "code" | "archive" | "font" | "design" | "application" | "shortcut";

export type FindParams = { item: ItemRef, version: string, request: number, 
/**
 * Letter case does not matter.
 */
text: string, 
/**
 * Number of matches to pass over.
 */
offset: number, };

export type FolderCapabilities = { canWrite: boolean, hasRecycleBin: boolean, isNetwork: boolean, 
/**
 * The path of the folder and the name of an item do not lead to the item; ask
 * `browse.itemPaths` instead. So it is in a library, in the list of network computers and
 * on a phone.
 */
isVirtual?: boolean, };

/**
 * What a folder tile shows: how many items it has and which of them to draw.
 */
export type FolderSummary = { path: string, items: number, 
/**
 * Up to three paths whose thumbnails represent the folder.
 */
samples: Array<string>, };

export type ForgottenRecent = { 
/**
 * For `library.restoreRecent`. Kept in memory only, so that nothing of it stays on the
 * disk, and until `library.clearRecent` or until the user excludes a folder or turns the
 * setting off. `null` when nothing was forgotten.
 */
forgotten: string | null, };

export type FoundGroup = { title: string, hits: Array<FoundItem>, };

export type FoundItem = { hit: SearchHit, 
/**
 * Why the item fits the description.
 */
reason: string, };

export type GlobalShortcut = { 
/**
 * For example `Alt+Space`; `null` turns the shortcut off.
 */
shortcut: string | null, };

/**
 * The global shortcut was pressed. Sent to one window, which has come to the front; a new one
 * is opened when there is none.
 */
export type GlobalShortcutPressed = Record<symbol, never>;

export type GlobalShortcutState = { shortcut: string | null, 
/**
 * `false` when another application uses it.
 */
active: boolean, };

export type GroupKey = "modified" | "kind" | "size" | "tag" | "initial";

/**
 * The interface owns the wording.
 */
export type GroupLabel = { "by": "modified", "value": DateRange } | { "by": "kind", "value": FileKind } | { "by": "size", "value": SizeRange } | { "by": "tag", "value": string | null } | { "by": "initial", "value": string };

export type Heading = { title: string, 
/**
 * Depth, from 0.
 */
level: number, 
/**
 * Position of its block.
 */
block: number, 
/**
 * Page or slide, from 1; `null` when the file does not tell, as in [`Paragraph::page`].
 */
page: number | null, };

export type HiddenFolders = { paths: Array<string>, };

export type Highlights = { ranges: Array<Array<TextRange>>, };

/**
 * Number of pixels for each of 256 values, relative to the highest number of the four, 0 to 1.
 */
export type Histogram = { red: Array<number>, green: Array<number>, blue: Array<number>, luminance: Array<number>, };

export type HistogramParams = { item: ItemRef, edit: ImageEdit | null, request: number, };

/**
 * Everything that is done to a picture, in the order of the fields.
 *
 * It always starts from the original, so that saving again and again loses nothing. The
 * original is the one that is kept, see [`EditedImage`], or else the file as it is. An edit
 * describes the whole result: begin with [`EditedImage::edit`] to go on with an earlier one.
 *
 * A value outside its range makes the request fail with `invalidRequest`.
 */
export type ImageEdit = { 
/**
 * Clockwise quarter turns, 0 to 3, of the picture as it is shown.
 */
quarterTurns: number, flipHorizontal: boolean, flipVertical: boolean, 
/**
 * Degrees, -45 to 45, clockwise.
 */
straighten: number, 
/**
 * Perspective correction, -1 to 1. A positive value enlarges the left side.
 */
perspectiveX: number, 
/**
 * A positive value enlarges the top.
 */
perspectiveY: number, 
/**
 * Relative to the frame, 0 to 1. The frame is what straightening and perspective leave
 * without empty corners: the largest part around the center that has the proportions of
 * the turned picture. Nothing is enlarged for it, so it has fewer pixels.
 * `media.editFrame` tells how many.
 */
crop: Crop | null, 
/**
 * Pixels after cropping, at most 32,768 and at most 268 million together, or else saving
 * fails with `tooLarge`. With one of the two the proportions stay. The picture may be
 * enlarged.
 */
outputWidth: number | null, outputHeight: number | null, adjust: Adjustments, };

export type ImageFormat = "jpeg" | "png" | "tiff";

export type IndexEstimates = { 
/**
 * For each path, about how many minutes it takes until all names in it can be searched, 1
 * at least. The contents of documents follow in the background and are not included.
 * `null` when the location cannot be read.
 */
minutes: Array<number | null>, };

export type IndexLocation = { path: string, 
/**
 * A location that is switched off stays in the list. Its index is deleted, unless it is
 * part of another location that is switched on.
 */
enabled: boolean, };

/**
 * Replaces all locations and excluded folders.
 */
export type IndexLocations = { locations: Array<IndexLocation>, excluded: Array<string>, };

export type IndexPause = { paused: boolean, };

export type IndexState = "notIndexed" | "building" | "rebuilding" | "paused" | "updating" | "ready" | "offline" | "failed";

export type IndexStatus = { locations: Array<IndexedLocation>, 
/**
 * Folders left out, with everything below them.
 */
excluded: Array<string>, 
/**
 * Documents whose contents are still to be read.
 */
pendingContents: number, 
/**
 * By the user, see `search.pauseIndexing`. Stays so after a restart.
 */
paused: boolean, diskBytes: number, };

export type IndexedLocation = { path: string, enabled: boolean, state: IndexState, items: number, 
/**
 * Estimate from 0 to 1 while the state is `building`, `rebuilding` or `updating`, if there
 * is one.
 */
progress: number | null, updatedMs: number | null, 
/**
 * Minutes between checks for changes. `null` when changes arrive at once.
 */
checkMinutes: number | null, 
/**
 * The outermost location that contains this one and is switched on. This one is indexed
 * with it and has its state, also when it is switched off itself; its items are counted
 * there, so `items` is 0. Leave this location out when adding up items or progress.
 */
partOf: string | null, };

export type Integration = { defaultFileManager: boolean, startWithWindows: boolean, };

export type InvokeVerb = { menu: number, verb: number, };

export type ItemDetails = { path: string, state: ItemState, 
/**
 * By the extension while the item cannot be read, so never `folder` then; `library` knows
 * what was a folder.
 */
kind: FileKind, 
/**
 * `null` for folders and for items that cannot be read.
 */
size: number | null, modifiedMs: number | null, };

export type ItemDetailsList = { 
/**
 * Same order as the request.
 */
items: Array<ItemDetails>, };

/**
 * What the properties show at once. A value is `null` when the items differ.
 */
export type ItemFacts = { 
/**
 * Name of the type, in the language of Windows.
 */
typeName: string | null, createdMs: number | null, modifiedMs: number | null, accessedMs: number | null, readOnly: boolean | null, hidden: boolean | null, };

/**
 * An item that an operation could not deal with.
 */
export type ItemFailure = { 
/**
 * Unique in the task. A failure of a later attempt has another one.
 */
id: number, error: ErrorInfo, };

export type ItemRecord = { path: string, 
/**
 * Whether it is a folder, or was when it was last there. `null` when nothing is known.
 */
folder: boolean | null, 
/**
 * Tag identifiers.
 */
tags: Array<string>, 
/**
 * Note on a file, or description of a folder.
 */
note: string | null, 
/**
 * View remembered for a folder, owned by the interface.
 */
view: unknown, };

export type ItemRecords = { 
/**
 * Only items that have something stored.
 */
items: Array<ItemRecord>, };

/**
 * Points at a file or folder. Paths are written as [`crate::path`] says.
 *
 * Prefer `entry` for items that come from an open listing: it also works for names that
 * cannot be represented as Unicode text. An entry number belongs to one name for as long as
 * the listing is open: refreshing keeps it, and the number of a removed item is not used
 * again, so a command can never reach a different file than the one on screen.
 */
export type ItemRef = { "kind": "path", path: string, } | { "kind": "entry", listing: ListingId, entry: number, };

export type ItemState = "present" | "missing" | "offline";

/**
 * Items that a running operation has finished with. Sent in groups while it runs, so that
 * open folders, tags, notes and favourites can follow without reading the disk again.
 *
 * Everything in one event happened at once: `from` and `removed` are paths before it, `to`
 * and `created` are paths after it. Two items that exchange their names are two entries of
 * `moved`. What depends on an earlier change comes in a later event. Items that change at once
 * but do not fit into one event, such as thousands that get each other's names, come in several,
 * see `ItemsChanged::continues`.
 *
 * The contents of a folder are not listed when all of it was copied, moved, restored or
 * deleted. They are when it was merged into a folder that was there, and when only a part of
 * it is done, for example after a failure or `ops.cancel`: then each item that has arrived or
 * is gone is listed. Once the source folder is deleted, it is in `removed` after a merge.
 * Otherwise it is in `moved`, to the folder that the operation made for it, and what is in
 * that folder already stays as it is.
 */
export type ItemsChanged = { task: TaskId, 
/**
 * When the operation last began to work, not when it was put in the queue: undoing, redoing
 * and trying again each begin anew. When a target is neither in `removed` nor a source in
 * the same event, nothing was there. So what the user wrote about that path since then is
 * meant for the item that arrived there.
 */
startedMs: number, 
/**
 * The folder that the user chose in `Copy`, `Move` or `Extract`, or that `CreateFolder`
 * made for the items. `null` for other operations, for those of an assistant, and when one
 * is undone or redone.
 */
destination: string | null, 
/**
 * New and copied items.
 */
created: Array<string>, 
/**
 * Renamed or moved, also to another drive.
 */
moved: Array<PathChange>, 
/**
 * Items that are back after they were deleted: restored from the recycle bin, or by undoing
 * or redoing an operation, also folders that this creates again. From where they were
 * deleted, and to where they are now. They are not in `created`.
 */
restored: Array<RestoredItem>, 
/**
 * Deleted or recycled, but not what is deleted from the recycle bin: another item can have
 * its former path. An item that `created`, `moved` or `restored` has replaced is here as
 * well, with the path that both have, and all that was written about it until now belongs
 * to it. When it goes long before the other arrives, as a folder that is replaced from
 * another drive, an event of its own says so at once.
 */
removed: Array<string>, 
/**
 * An event has at most 200 entries in all of its lists together. `true` only when a change
 * that happened at once does not fit: then the next event of this task has more of it, with
 * the same `started_ms` and `destination`. Whoever follows items has to wait for all parts, up
 * to the one with `false`, and to apply them as if they were one event. The last part always
 * comes, also after `ops.cancel` or a failure.
 */
continues: boolean, };

export type ItemsParams = { items: Array<ItemRef>, };

export type Journal = { entries: Array<JournalEntry>, };

export type JournalChange = { 
/**
 * `null` when the operation created the item.
 */
before: string | null, 
/**
 * `null` when the operation removed the item.
 */
after: string | null, };

/**
 * What an entry of the journal did, item by item.
 */
export type JournalChanges = { changes: Array<JournalChange>, };

export type JournalChangesQuery = { 
/**
 * `JournalEntry::id`.
 */
entry: string, 
/**
 * Number of changes to pass over.
 */
offset: number, 
/**
 * At most 200 are returned.
 */
limit: number, };

export type JournalEntry = { id: string, 
/**
 * When it ended.
 */
atMs: number, operation: OperationSummary, 
/**
 * How it ended: `done`, `partial`, `failed` or `cancelled`. Retrying the failed items, or
 * skipping them, changes this entry and adds none.
 */
state: OperationState, 
/**
 * The copies were compared with the originals.
 */
verified: boolean, 
/**
 * Number and size of what was finished, without `skipped_items`.
 */
items: number, bytes: number, 
/**
 * As in `OperationStatus`.
 */
skippedItems: number, undone: boolean, canUndo: boolean, };

export type JournalEntryParams = { 
/**
 * `JournalEntry::id`.
 */
entry: string, };

export type JournalPart = "all" | "automated" | "transfers";

export type JournalQuery = { limit: number, part: JournalPart, 
/**
 * Return entries older than this one.
 */
before: string | null, };

export type KeyFrame = { timeMs: number, url: string, };

export type KeyFrames = { 
/**
 * 5, evenly distributed; fewer of a video that is shorter than 5 seconds.
 */
items: Array<KeyFrame>, };

/**
 * Folders of the user that Windows keeps track of, wherever they are. The interface owns the
 * names, because its language can differ from that of Windows.
 */
export type KnownFolder = "home" | "desktop" | "documents" | "downloads" | "pictures" | "music" | "videos";

export type Layer = { name: string, kind: LayerKind, };

export type LayerKind = "picture" | "text" | "shape" | "group" | "adjustment" | "smartObject";

export type Layers = { 
/**
 * From the top, at most 200. Groups come before what is inside them.
 */
items: Array<Layer>, total: number, };

/**
 * Stored information changed; reload what is on screen.
 */
export type LibraryChanged = { tags: boolean, favorites: boolean, 
/**
 * Recent items and destinations, frequent folders or the hidden ones.
 */
recent: boolean, 
/**
 * Saved searches or the search history.
 */
searches: boolean, 
/**
 * Items whose record changed, at most 200.
 */
paths: Array<string>, 
/**
 * More records changed than `paths` holds.
 */
more: boolean, };

export type ListingGroup = { firstRow: number, label: GroupLabel, };

/**
 * Where the groups of a listing start. Sent just before the `Order` frame with the same
 * revision, and drawn once both are there; groups of another revision no longer apply. Without
 * grouping nothing is sent. Folding a group is up to the interface, which has all rows.
 */
export type ListingGroups = { listing: ListingId, revision: number, 
/**
 * Top to bottom; the first one starts at row 0.
 */
groups: Array<ListingGroup>, };

/**
 * Highlights for the rows of a filtered listing.
 */
export type ListingHighlights = { listing: ListingId, 
/**
 * The filter text of the view.
 */
text: string, entries: Array<number>, };

/**
 * An open, sorted and filtered folder view.
 */
export type ListingId = number;

/**
 * Rows follow as binary frames (`listing` module), the first of them as soon as the first
 * screen can be drawn.
 */
export type ListingOpened = { listing: ListingId, 
/**
 * The path with its real letter case and links resolved for display.
 */
path: string, breadcrumbs: Array<Breadcrumb>, capabilities: FolderCapabilities, 
/**
 * Set when the location is offline and stored contents are shown instead.
 */
cachedAtMs: number | null, };

export type ListingParams = { listing: ListingId, };

export type ListingProgress = { listing: ListingId, loaded: number, 
/**
 * Known for locations that report it, such as archives.
 */
total: number | null, complete: boolean, 
/**
 * Reading stopped early; rows already sent stay valid.
 */
error: ErrorInfo | null, };

/**
 * The connection to a location was lost or is back, while its listing is open. Rows follow
 * when they differ from those on screen.
 */
export type ListingSource = { listing: ListingId, 
/**
 * As in `ListingOpened`; `null` when the rows are current again.
 */
cachedAtMs: number | null, };

export type LocalModel = { "state": "notInstalled", downloadBytes: number, } | { "state": "downloading", doneBytes: number, totalBytes: number, } | { "state": "installed", bytes: number, } | { "state": "failed", error: ErrorInfo, };

export type Location = { kind: LocationKind, 
/**
 * Which one, for `knownFolder`.
 */
known?: KnownFolder, path: string, label: string, 
/**
 * `false` also while `checking`.
 */
online: boolean, 
/**
 * Whether it can be reached is not known yet. `browse.locationsChanged` follows.
 */
checking?: boolean, totalBytes: number | null, freeBytes: number | null, };

export type LocationKind = "fixed" | "removable" | "network" | "optical" | "cloud" | "knownFolder" | "library" | "linux" | "portable";

export type Locations = { items: Array<Location>, };

/**
 * The dialog of Windows. It also asks for the user name and the password.
 */
export type MapDrive = { 
/**
 * Shared folder to suggest, such as `\\server\share`.
 */
path: string | null, };

/**
 * How the text matched, best first.
 */
export type MatchMethod = "exact" | "prefix" | "substring" | "pinyinFull" | "pinyinInitials" | "pinyinMixed" | "wordInitials" | "similarSound" | "fuzzy" | "content";

/**
 * Matches short lists that are not files: commands, settings, folders to move to.
 */
export type MatchTexts = { text: string, candidates: Array<string>, };

export type Matches = { 
/**
 * In reading order, at most 200.
 */
items: Array<PageMatch>, 
/**
 * In the whole document.
 */
total: number, };

/**
 * Where the interface draws the button that maximises the window, in CSS pixels. Windows shows
 * its layouts only over a real window, so the host lays an invisible one over the button. The
 * button gets no pointer events after that: it is drawn from `app.maximizeButtonChanged`, and
 * the host carries out the click. It stays reachable by keyboard.
 */
export type MaximizeButton = { x: number, y: number, 
/**
 * 0 while the button is not shown or something covers it, such as a dialog.
 */
width: number, height: number, };

export type MaximizeButtonState = { hovered: boolean, pressed: boolean, };

export type McpAccess = "readOnly" | "readAndOrganise";

export type McpAnswer = { id: string, approved: boolean, 
/**
 * Changes the user accepted.
 */
acceptedChanges: Array<number>, };

/**
 * An application asks to connect or to make changes; answered with `mcp.answer`.
 */
export type McpApproval = { id: string, client: McpClient, 
/**
 * `null` when the application asks to connect.
 */
plan: ChangePlan | null, };

export type McpClient = { id: string, name: string, access: McpAccess, folders: Array<string>, lastUsedMs: number | null, };

export type McpClientParams = { id: string, };

export type McpStatus = { enabled: boolean, 
/**
 * Command line that other applications use to connect.
 */
connectCommand: string, clients: Array<McpClient>, };

/**
 * Adds up files and folders with everything inside. Links are counted, not followed.
 */
export type MeasureItems = { 
/**
 * Number chosen by the interface, unique in the window.
 */
measure: number, items: Array<ItemRef>, };

export type MeasureParams = { measure: number, };

/**
 * The answer to `browse.measure`, and the sums so far in the event, which is sent several
 * times a second to the window that asked.
 */
export type Measured = { measure: number, files: number, 
/**
 * Folders inside the items, not the items themselves.
 */
folders: number, bytes: number, 
/**
 * Space that is taken on the disk: less for compressed files and files in the cloud.
 */
diskBytes: number, 
/**
 * Folders whose contents are missing from the sum, for example for lack of rights.
 */
unreadable: number, };

/**
 * A command that the person chose in the menu of Windows and that GoodFiles carries out
 * itself, with its own progress and undo. Everything else has been done already.
 */
export type MenuCommand = "open" | "cut" | "copy" | "paste" | "pasteShortcut" | "createShortcut" | "delete" | "rename" | "properties";

/**
 * Asks for a context menu.
 */
export type MenuParams = { 
/**
 * Empty asks for the menu of `folder` itself.
 */
items: Array<ItemRef>, 
/**
 * The folder that is open. `null` for items that come from several folders, such as search
 * results; Windows then offers only what applies to all of them.
 */
folder: string | null, };

/**
 * Every item with the tag `from` gets the tag `into`, and `from` is deleted.
 */
export type MergeTagsParams = { from: string, into: string, };

export type MoveTab = { 
/**
 * As in a session; the host does not look inside.
 */
tab: unknown, to: TabTarget, };

/**
 * A document type that an application has registered for "New".
 */
export type NewFileType = { 
/**
 * With the dot.
 */
extension: string, 
/**
 * Name of the type, in the language of Windows.
 */
label: string, 
/**
 * PNG as a data URL.
 */
icon: string | null, 
/**
 * For `createFile`; `null` creates an empty file.
 */
template: string | null, };

export type NewFileTypes = { types: Array<NewFileType>, };

/**
 * Text of a notification, written by the interface in its language.
 */
export type Notification = { 
/**
 * Comes back in `shell.notificationActivated`. A later one with the same id replaces it.
 */
id: string, title: string, body: string, };

/**
 * Sent to the window that asked for the notification, or to another one when it has closed. The
 * window has come to the front.
 */
export type NotificationActivated = { id: string, };

export type OpenItems = { items: Array<ItemRef>, 
/**
 * Identifier from `shell.openWithApps`; the default application when absent.
 */
app: string | null, };

export type OpenListingParams = { 
/**
 * As the user may type it: also with quotation marks, `~`, `%VARIABLES%`, or a location of
 * Windows such as `shell:Downloads`.
 */
path: string, view: ViewSpec, 
/**
 * Reads the folder with administrator rights through `ops.readProtected`, after
 * `accessDenied` and only when the user asks for it. Windows asks for permission at every
 * reading, so changes appear only with `browse.refresh`.
 */
elevated?: boolean, };

/**
 * Another process asked for a folder to be shown (default file manager, second launch). Sent
 * to a window that is already open; a new one gets it from `app.start`.
 */
export type OpenRequested = { path: string, 
/**
 * Items to select inside the folder.
 */
select: Array<string>, 
/**
 * `false` shows it in the current tab, because the window has appeared for this folder and
 * has nothing else to show.
 */
newTab: boolean, };

export type OpenWindowInfo = { id: number, 
/**
 * Title of its page.
 */
title: string, 
/**
 * The window that asks.
 */
current: boolean, };

export type OpenWindowParams = { 
/**
 * Folder shown in the only tab; the home page when absent.
 */
path?: string, };

export type OpenWindows = { 
/**
 * The one used last comes first.
 */
windows: Array<OpenWindowInfo>, };

export type OpenWithApp = { id: string, name: string, 
/**
 * Opens these items unless another one is chosen.
 */
default: boolean, recommended: boolean, 
/**
 * PNG as a data URL.
 */
icon: string | null, };

export type OpenWithApps = { apps: Array<OpenWithApp>, };

/**
 * Contents are deleted for good only in these cases, each of which the user has to have agreed to:
 *
 * - `DeletePermanently`, `Purge` and `EmptyRecycleBin`;
 * - `ConflictDecision` with `replace` or `keepNewer`, for a file whose `replaced_is_kept` is
 *   `false`;
 * - `ResolveConflicts::replace_for_good` and `SyncChange::replace_for_good`, for files that the
 *   recycle bin does not take.
 *
 * Nothing else does, in particular not `on_conflict`, undoing, redoing, or an attempt at failed
 * items that goes beyond what was agreed to. What the recycle bin does not take stays where it is
 * and fails with `noRecycleBin`.
 *
 * The recycle bin itself has a limit. When something new goes there, Windows removes the oldest
 * items for good to make room, and nobody is asked. That is why "kept" and "can be undone" hold
 * only as long as the item is in the bin. An operation never causes it for what it is about:
 *
 * - Items that one operation recycles, or replaces, count together. Those with which the limit
 *   would be exceeded count as too big, so that an operation never pushes out what it has put
 *   there itself.
 * - Restoring and undoing take all the items they need out of a bin before they put anything into
 *   the same bin. What is not restored in the end, as after `ops.cancel`, a failure or a decision
 *   to skip, goes back and stays in the bin.
 *
 * A file that is replaced stays until the new one is complete. A folder that is replaced goes to
 * the recycle bin before the new one arrives from another drive. A move to another drive
 * deletes a file only after its copy is complete and has the name at the target, and only while
 * the file is as it was when it was copied.
 */
export type Operation = { "kind": "copy", items: Array<ItemRef>, target: string, options: TransferOptions, } | { "kind": "move", items: Array<ItemRef>, target: string, options: TransferOptions, } | { "kind": "arrange", 
/**
 * Folders to create first, each after the folder that contains it.
 */
folders: Array<string>, moves: Array<Relocation>, options: TransferOptions, } | { "kind": "rename", changes: Array<RenameChange>, } | { "kind": "recycle", items: Array<ItemRef>, } | { "kind": "deletePermanently", items: Array<ItemRef>, } | { "kind": "createFolder", parent: string, name: string, 
/**
 * Put into the new folder. Creating it is undone together with this.
 */
items: Array<ItemRef>, 
/**
 * Copies the items instead of moving them.
 */
copy: boolean, } | { "kind": "createFile", parent: string, name: string, template: string | null, } | { "kind": "createFromClipboard", parent: string, 
/**
 * Without extension, which follows from the content. `null` chooses a name.
 */
name: string | null, } | { "kind": "createShortcut", items: Array<ItemRef>, target: string, } | { "kind": "compress", items: Array<ItemRef>, 
/**
 * Its extension chooses the format.
 */
archive: string, level: CompressionLevel, 
/**
 * For formats that can be encrypted.
 */
password: Secret | null, } | { "kind": "extract", archives: Array<ItemRef>, target: string, 
/**
 * Paths inside the archive, with `/` between folders. Empty means everything.
 */
entries: Array<string>, 
/**
 * Each archive gets a new folder in `target`, named after it. When that name is taken,
 * it is the next free one, such as `name (2)`, whatever `on_conflict` says.
 */
ownFolder: boolean, 
/**
 * As in `TransferOptions`, for what is placed in `target`.
 */
onConflict: Resolution | null, 
/**
 * When it is missing or wrong, nothing of that archive is written, also if some of it is
 * not encrypted, and there is one `passwordRequired` for the archive, with its path.
 * That is found out before names are compared with the target. The other archives are
 * extracted.
 */
password: Secret | null, } | { "kind": "setAttributes", items: Array<ItemRef>, 
/**
 * Also renames the item, so that both changes are undone together. `null` keeps the
 * name. With more than one item, it is an `invalidRequest`. When the name is taken, the
 * operation fails with `alreadyExists` and changes nothing.
 */
newName: string | null, 
/**
 * `null` leaves an attribute as it is.
 */
readOnly: boolean | null, hidden: boolean | null, 
/**
 * Also everything inside the folders among the items.
 */
recursive: boolean, } | { "kind": "checksum", items: Array<ItemRef>, algorithm: ChecksumAlgorithm, } | { "kind": "compare", left: string, right: string, 
/**
 * Reads files of equal size to their end. Without it, size and date decide.
 */
contents: boolean, 
/**
 * Also what is inside of folders that both sides have. Without it, those folders are
 * not looked into and never among the differences, whatever they contain.
 */
recursive: boolean, } | { "kind": "synchronise", left: string, right: string, changes: Array<SyncChange>, verify: boolean, } | { "kind": "restore", 
/**
 * `RecycledItem::id`.
 */
items: Array<string>, 
/**
 * Folder for all of them. `null` puts each one back where it was.
 */
target: string | null, } | { "kind": "restoreAll", scope: RecycleScope, } | { "kind": "restoreVersion", 
/**
 * `Version::path`. A folder is united with the present one: files of the same name are
 * replaced, and those that came later stay.
 */
version: string, 
/**
 * New path of the item, including the name, which can be missing by now.
 */
target: string, } | { "kind": "purge", 
/**
 * `RecycledItem::id`. An empty list is invalid, so that a mistake cannot delete
 * everything.
 */
items: Array<string>, } | { "kind": "emptyRecycleBin", scope: RecycleScope, };

export type OperationKind = "copy" | "move" | "arrange" | "rename" | "recycle" | "deletePermanently" | "create" | "compress" | "extract" | "restore" | "purge" | "setAttributes" | "checksum" | "compare" | "synchronise";

export type OperationList = { items: Array<OperationStatus>, };

export type OperationState = "queued" | "preparing" | "running" | "paused" | "needsDecision" | "verifying" | "done" | "partial" | "failed" | "cancelled";

/**
 * Sent as `ops.statusChanged` whenever the state or the conflicts change, and otherwise at most
 * every 100 ms for each operation.
 */
export type OperationStatus = { task: TaskId, operation: OperationSummary, 
/**
 * Whether this makes the change, or undoes or repeats an earlier one.
 */
step: OperationStep, state: OperationState, 
/**
 * Why, while the state is `paused`.
 */
paused: PauseReason | null, 
/**
 * Something was written, moved or deleted, also if it was only a new folder or an
 * unfinished file. Until then, `ops.cancel` leaves everything as it was.
 */
hasChanges: boolean, doneItems: number, totalItems: number, doneBytes: number, totalBytes: number, bytesPerSecond: number, remainingMs: number | null, current: string | null, 
/**
 * Undecided ones, at most 100; more follow when these are decided.
 */
conflicts: Array<Conflict>, 
/**
 * All undecided ones that were found so far.
 */
openConflicts: number, 
/**
 * Items that were left alone, because of a decision or `ops.skipFailed`. With any of them,
 * `done` does not mean that every chosen item arrived.
 */
skippedItems: number, failedItems: number, 
/**
 * The first 100 of them; `ops.failures` returns all.
 */
failures: Array<ItemFailure>, 
/**
 * Something of it can be undone. Files that were deleted for good do not come back. `false`
 * when undoing would have to recycle new items that the bin does not take, as after a copy to
 * a network location or of more than the limit of the bin.
 */
canUndo: boolean, 
/**
 * `JournalEntry::id` for `ops.undoEntry`. `null` while the operation runs, also while failed
 * items are tried again, and when it is not in the journal.
 */
entry: string | null, };

export type OperationStep = "do" | "undo" | "redo";

export type OperationSummary = { kind: OperationKind, origin: Origin, source: string | null, target: string | null, 
/**
 * Items that were chosen: 5 for five folders, whatever they contain. 0 when the operation
 * has none, as for `EmptyRecycleBin`.
 */
chosenItems: number, 
/**
 * Name of the first item, for labels such as "3 items including …".
 */
sample: string | null, 
/**
 * Kind of that item. `null` when it is not known, such as before `preparing` is over.
 */
sampleKind: FileKind | null, };

export type Origin = { "kind": "user" } | { "kind": "ai", plan: string, } | { "kind": "mcp", client: string, plan: string, };

export type OutlineItem = { title: string, page: number, 
/**
 * Depth, from 0.
 */
level: number, };

export type PageMatch = { page: number, 
/**
 * More than one when the match continues on the next line.
 */
areas: Array<Area>, };

export type PageParams = { item: ItemRef, version: string, 
/**
 * From 1.
 */
page: number, request: number, };

/**
 * Text that lies on the picture of a page, so that it can be selected.
 */
export type PageText = { 
/**
 * In reading order.
 */
lines: Array<TextLine>, };

export type Paragraph = { text: string, 
/**
 * Page on which the paragraph begins, slide or sheet, from 1. `null` when the file does
 * not tell: plain text has no pages, and a text document has them only when the program
 * that saved it noted its page breaks. Never estimated.
 */
page: number | null, };

/**
 * The files were pasted completely. After a move this empties the clipboard, so that they
 * cannot be pasted twice, and tells the application that filled it. That application is not
 * asked to delete anything, because `ops` has moved the files. Not called after a transfer that
 * was cancelled or left files behind.
 */
export type PasteFinished = { 
/**
 * `ClipboardFiles::version` of what was pasted. When the clipboard has changed since then,
 * nothing happens.
 */
version: number, effect: TransferEffect, };

export type PathChange = { from: string, to: string, };

export type PathParams = { path: string, };

export type PathSuggestions = { paths: Array<string>, };

export type PathsParams = { paths: Array<string>, };

/**
 * Whatever writes contents pauses for the reasons that are not up to the user, and loses nothing
 * of what is done: copies, moves and restored items that go to another drive, compressing and
 * extracting, synchronisation, and `RestoreVersion`. Other steps are short and fail.
 *
 * When the user pauses an operation that waits already, the reason becomes `user`, and it does not
 * go on by itself any more.
 */
export type PauseReason = { "kind": "user" } | { "kind": "connectionLost", path: string, } | { "kind": "driveRemoved", path: string, } | { "kind": "diskFull", path: string, 
/**
 * How much more has to be free.
 */
missingBytes: number, };

/**
 * Timing marks recorded by the interface; see docs/architecture/performance.md.
 */
export type PerfMark = { name: string, 
/**
 * Milliseconds since the process started.
 */
atMs: number, durationMs?: number, };

export type PerfMarks = { marks: Array<PerfMark>, };

export type PerformAction = { action: SystemAction, items: Array<ItemRef>, };

export type PermissionEntry = { 
/**
 * User or group. The identifier when Windows knows no name for it.
 */
name: string, allow: boolean, rights: Rights, inherited: boolean, 
/**
 * Applies to the item itself, not only to what is inside.
 */
here: boolean, 
/**
 * Applies to the contents of the folder, or to some of them.
 */
contents: boolean, };

export type Permissions = { owner: string | null, entries: Array<PermissionEntry>, 
/**
 * The current user may change them, on `SystemPage::Security`.
 */
canChange: boolean, };

export type PickKind = "file" | "folder" | "saveFile";

export type PickParams = { kind: PickKind, suggestedName: string | null, extensions: Array<string>, };

export type Picked = { path: string | null, };

/**
 * Area for the preview program of another application, in CSS pixels. Its window lies over the
 * page, so the interface moves it with the page and hides it below menus and dialogs.
 */
export type PlacePreview = { 
/**
 * `null` closes the preview.
 */
item: ItemRef | null, x: number, y: number, 
/**
 * 0 hides it for a moment and keeps it open.
 */
width: number, height: number, 
/**
 * Moves the keyboard into the preview. Esc and F6 bring it back to the page.
 */
focus: boolean, };

export type Point = { x: number, y: number, };

export type Preview = { "kind": "none" } | { "kind": "program" } | { "kind": "image", url: string, 
/**
 * Neither is 0.
 */
width: number, height: number, 
/**
 * Moves when it is shown at full size.
 */
animated: boolean, 
/**
 * An original is kept, so that it can be restored.
 */
edited: EditedImage | null, 
/**
 * `media.applyEdit` can replace the file. `false` for RAW, animations and files with
 * several pages or layers, of which only a copy can be saved, and for formats that
 * cannot be written, such as SVG.
 */
replaceable: boolean, 
/**
 * Of a Photoshop file.
 */
layers: Layers | null, } | { "kind": "pages", url: string, 
/**
 * Width and height of every page in points, as it is shown. Of the first 10,000 pages;
 * more are not shown.
 */
sizes: Array<[number, number]>, 
/**
 * At most 1,000.
 */
outline: Array<OutlineItem>, } | { "kind": "document", contents: RichText, 
/**
 * Headings of the whole document, at most 1,000.
 */
outline: Array<Heading>, 
/**
 * Picture of the first page, when the file contains one.
 */
cover: VisualInfo | null, 
/**
 * A preview program that is installed on this computer, such as that of Office, can
 * show it with its layout; see `shell.placePreview`.
 */
program: boolean, } | { "kind": "text", 
/**
 * The first 1 MB.
 */
text: string, 
/**
 * Name of the programming or data language, such as `json`.
 */
language: string | null, 
/**
 * Such as `UTF-8` or `gb18030`.
 */
encoding: string, 
/**
 * Lines in the whole file; `null` when it is too long to count.
 */
lines: number | null, truncated: boolean, 
/**
 * Markdown as it is meant to look; `media.richText` returns more.
 */
formatted: RichText | null, 
/**
 * Headings of the whole Markdown file, at most 1,000.
 */
outline: Array<Heading>, } | { "kind": "sheets", sheets: Array<Sheet>, } | { "kind": "media", 
/**
 * For a player, which asks for parts of the file. See above for `crossorigin`.
 */
url: string, video: boolean, width: number, height: number, durationMs: number, 
/**
 * Album cover, or a picture from the video.
 */
cover: VisualInfo | null, subtitles: Array<Subtitles>, } | { "kind": "archive", 
/**
 * At every depth.
 */
files: number, folders: number, 
/**
 * Once extracted.
 */
bytes: number, 
/**
 * Extracting needs a password.
 */
encrypted: boolean, 
/**
 * Even the names need the password. The numbers are then 0.
 */
namesEncrypted: boolean, } | { "kind": "font", 
/**
 * For `@font-face`.
 */
url: string, family: string, 
/**
 * Such as "Semibold Italic".
 */
style: string, 
/**
 * One for an ordinary font; the lowest and the highest of a variable one.
 */
weights: Array<number>, };

/**
 * Reading may take long, for example on a slow network. `request` is chosen by the caller,
 * here and in the other parameters that have it: every request of a window has a higher number
 * than the ones before; a page that was loaded anew may begin again. `media.cancelPreview`
 * gives one up.
 */
export type PreviewParams = { item: ItemRef, request: number, };

export type PreviewRequest = { request: number, };

export type Previewed = { 
/**
 * Stands for the contents of the file at this moment. Requests for more of the preview and
 * `media.applyEdit` carry it, and fail with `changed` when the file has changed since.
 */
version: string, preview: Preview, };

export type Properties = { items: Array<Property>, 
/**
 * The file could not be read, which is not the same as one without properties. Such as
 * `onlyInCloud`.
 */
error: ErrorInfo | null, };

export type PropertiesOfItems = { 
/**
 * Same order as the request.
 */
items: Array<Properties>, };

export type PropertiesParams = { 
/**
 * At most 200.
 */
items: Array<ItemRef>, 
/**
 * Only these, such as those of the visible columns. Empty means all.
 */
keys: Array<PropertyKey>, request: number, };

/**
 * A labelled fact about a file, such as the exposure time or the number of pages.
 */
export type Property = { key: PropertyKey, value: PropertyValue, };

/**
 * The interface owns the labels.
 */
export type PropertyKey = "title" | "author" | "dimensions" | "resolution" | "colorSpace" | "dateTaken" | "cameraMaker" | "cameraModel" | "lens" | "aperture" | "exposureTime" | "iso" | "focalLength" | "latitude" | "longitude" | "duration" | "videoCodec" | "audioCodec" | "framesPerSecond" | "bitRate" | "sampleRate" | "channels" | "album" | "artist" | "track" | "year" | "genre" | "pages" | "slides" | "sheets" | "words" | "rating";

export type PropertyValue = { "type": "text", "value": string } | { "type": "number", "value": number } | { "type": "bytes", "value": number } | { "type": "durationMs", "value": number } | { "type": "time", "value": number } | { "type": "dimensions", "value": { width: number, height: number, } };

export type ProposedChange = { id: number, path: string, change: ChangeKind, reason: string | null, problem: ErrorInfo | null, };

/**
 * Contents of a folder that needs administrator rights.
 */
export type ProtectedEntries = { entries: Array<ProtectedEntry>, };

export type ProtectedEntry = { 
/**
 * UTF-16 as stored, also when it is not valid Unicode.
 */
name: Array<number>, 
/**
 * `null` for folders.
 */
size: number | null, modifiedMs: number, createdMs: number, 
/**
 * `FILE_ATTRIBUTE_*` of Windows.
 */
attributes: number, 
/**
 * `IO_REPARSE_TAG_*` of Windows, which tells links from files in the cloud. 0 for
 * ordinary items.
 */
reparseTag: number, };

export type ProtectedFolder = { path: string, };

/**
 * Which query is meant. Whoever asks picks the numbers.
 */
export type QueryId = { 
/**
 * A place that shows results, such as a search page or the command bar; unique within its
 * window. The interface uses numbers below 1,000. Modules of the host use the others, a
 * different one for each piece of work.
 */
session: number, 
/**
 * Grows with every query of the session. A query replaces those with smaller numbers, and
 * one that arrives after its successor is dropped, whatever the order of arrival. Starts
 * at the current time in seconds, so that it also grows when the page is loaded again.
 */
number: number, };

/**
 * Asks how a name on the screen was matched by its sound.
 */
export type ReadingParams = { 
/**
 * The text that was searched for, as in `SearchParams`.
 */
text: string, 
/**
 * The name that was found.
 */
name: string, };

export type Readings = { 
/**
 * The Chinese characters that were found by their sound, in the order of the name. Empty
 * when the name matches in another way or not at all.
 */
characters: Array<CharacterReading>, };

export type RebuildParams = { 
/**
 * Locations to index again. Empty means all. Fails with `notFound` when one is not
 * switched on.
 */
paths: Array<string>, };

/**
 * Fetches files without a path into a temporary folder, from where the interface moves them to
 * the target with `ops`. What is left there is deleted by the host when the application ends.
 */
export type ReceiveFiles = { 
/**
 * Number chosen by the interface, unique in the window.
 */
receive: number, from: ReceiveFrom, };

export type ReceiveFrom = { "kind": "clipboard", version: number, } | { "kind": "drop" };

/**
 * Progress of `shell.receiveFiles`, sent several times a second to the window that asked.
 */
export type Received = { receive: number, doneBytes: number, 
/**
 * `null` when the source does not tell.
 */
totalBytes: number | null, finished: boolean, 
/**
 * Set with `finished`: the files and folders that were fetched completely.
 */
paths: Array<string>, 
/**
 * Set with `finished` when something is missing; `cancelled` after `shell.stopReceive`.
 */
error: ErrorInfo | null, };

/**
 * Folders that the user copied or moved something to, the latest first.
 */
export type RecentDestinations = { paths: Array<string>, };

export type RecentItem = { path: string, folder: boolean, 
/**
 * By the extension.
 */
kind: FileKind, openedMs: number, };

export type RecentItems = { items: Array<RecentItem>, 
/**
 * How many there are without the limit.
 */
total: number, };

export type RecentItemsQuery = { limit: number, 
/**
 * `true` for folders only, `false` for files only. Without it, both.
 */
folders?: boolean, };

export type RecentQuery = { limit: number, };

/**
 * The recycle bin of this user on one drive.
 */
export type RecycleBin = { 
/**
 * Root folder of the drive, such as `C:\`.
 */
drive: string, 
/**
 * `false` when Windows is set to delete at once on this drive. What was recycled before is
 * still there and counted.
 */
enabled: boolean, items: number, bytes: number, 
/**
 * Limit in the settings of Windows. `Recycle` fails with `noRecycleBin` for larger items.
 * The usual one of Windows when nobody has chosen one, and `null` when the size of the drive
 * cannot be read, in which case nothing counts as kept.
 */
capacity: number | null, };

/**
 * Items were recycled, restored or deleted, by whichever application. Sent at most once a
 * second, from the first `ops.recycleBins` or `ops.recycled` on.
 */
export type RecycleBinChanged = { 
/**
 * `RecycleBin::drive`.
 */
drives: Array<string>, };

export type RecycleBins = { 
/**
 * In the order of the drive letters. Drives that cannot have a bin are left out.
 */
bins: Array<RecycleBin>, };

/**
 * Which recycle bins an operation or a query concerns. It has to be stated: a request without
 * it is invalid and never means all.
 */
export type RecycleScope = { "kind": "all", } | { "kind": "drive", drive: string, };

export type RecycledItem = { 
/**
 * Identifies the item in the recycle bin. It is also the path of the item there: an
 * `ItemRef::Path` with it serves for thumbnails, previews, properties and sizes. Operations
 * other than `Restore` and `Purge` refuse it with `invalidRequest`.
 */
id: string, name: string, originalPath: string, kind: FileKind, 
/**
 * Of everything inside, for a folder. `null` when it is not known.
 */
size: number | null, deletedMs: number, 
/**
 * Whether the folder that contained it is still there. This and `name_taken` tell the
 * state at the time of the answer.
 */
originalFolderExists: boolean, 
/**
 * Whether something else has its name in that folder now.
 */
nameTaken: boolean, };

export type RecycledItems = { items: Array<RecycledItem>, 
/**
 * Where the next page begins, also when items are deleted or restored in the meantime.
 * `null` at the end.
 */
next: string | null, 
/**
 * Number and size of everything that meets the conditions, on all pages.
 */
totalItems: number, totalBytes: number, 
/**
 * How many items of each kind meet the conditions other than `kinds`. Kinds without any
 * are left out.
 */
kinds: Array<RecycledKind>, };

export type RecycledKind = { kind: FileKind, items: number, };

/**
 * Items must meet every condition that is set.
 */
export type RecycledQuery = { scope: RecycleScope, sort: RecycledSortKey, descending: boolean, collation: ChineseCollation, 
/**
 * Text in the name; matched like a search, pinyin included. Empty means all.
 */
filter: string, 
/**
 * Only these kinds. Empty means all.
 */
kinds: Array<FileKind>, deletedAfterMs: number | null, deletedBeforeMs: number | null, 
/**
 * At most 200 are returned.
 */
limit: number, 
/**
 * `RecycledItems::next` of the previous answer to the same query. `null` starts with the
 * first item.
 */
after: string | null, };

export type RecycledSortKey = "name" | "originalPath" | "deleted" | "kind" | "size";

export type ReleaseParams = { 
/**
 * Addresses exactly as they were requested, including the size.
 */
urls: Array<string>, };

export type Relocation = { item: ItemRef, 
/**
 * New path, including the name.
 */
path: string, };

export type RemovalPhase = "requested" | "failed" | "removed";

export type RenameChange = { item: ItemRef, newName: string, };

export type RenameDrive = { path: string, label: string, };

export type RenameProblems = { 
/**
 * Same order as the request; `null` where the name is valid.
 */
problems: Array<ErrorInfo | null>, };

export type Resolution = "merge" | "replace" | "keepBoth" | "keepNewer" | "skip";

export type ResolveConflicts = { task: TaskId, 
/**
 * Those about conflicts that are no longer there are passed over.
 */
decisions: Array<ConflictDecision>, 
/**
 * Decides all other conflicts of the operation, also those still to come. A folder is
 * never replaced this way, only by a decision of its own:
 *
 * - two folders are united, unless this is `skip` or `keepBoth`, also when the operation
 *   itself has brought one of them;
 * - a file and a folder with the same name are still asked about, unless this is `skip`
 *   or `keepBoth`.
 *
 * Nor does it replace what the operation itself has brought: when two of its files get the
 * same name, `replace` and `keepNewer` keep both. The others mean what they always do: the
 * second is skipped, gets another name, or is united with the first. It does not settle a
 * conflict that came back because a file was changed.
 */
rest: Resolution | null, 
/**
 * The user was told that files which the recycle bin does not take are gone for good, and
 * `rest` may replace them. With `false`, conflicts whose `replaced_is_kept` is `false` are
 * still asked about, unless `rest` leaves the existing item alone. Does not concern
 * `decisions`: whoever chooses there has seen the conflict.
 */
replaceForGood: boolean, };

export type ResolvedTheme = "light" | "dark";

export type RestoreOriginals = { items: Array<ItemRef>, 
/**
 * Saves all originals of the files beside them, under names that are free, and leaves the
 * files alone.
 */
asCopy: boolean, };

export type RestoreRecentParams = { forgotten: string, };

export type RestoredItem = { from: string, to: string, 
/**
 * Tells apart several items that were deleted at the same path. `null` for a folder that
 * is created again.
 */
deletedMs: number | null, };

export type RetryFailures = { task: TaskId, 
/**
 * `ItemFailure::id`; those that are no longer there are passed over. `null` means all and has
 * to be stated. An empty list is an `invalidRequest`.
 */
failures: Array<number> | null, };

export type RevertTagsParams = { change: string, 
/**
 * Makes the change again after it was undone.
 */
redo?: boolean, };

/**
 * Text with its structure. The interface draws it with its own fonts and colors.
 */
export type RichText = { 
/**
 * At most 200, and not much more than 256 KB of text.
 */
blocks: Array<Block>, 
/**
 * Position of the first block that follows, for `media.richText`. `null` at the end.
 */
next: number | null, };

export type RichTextQuery = { item: ItemRef, 
/**
 * See [`Previewed::version`], here and in the other queries.
 */
version: string, 
/**
 * Position of the first block, from 0.
 */
from: number, request: number, };

/**
 * The levels of the Windows dialog.
 */
export type Rights = "fullControl" | "modify" | "readAndExecute" | "listFolderContents" | "read" | "write" | "special";

export type SaveMode = { "kind": "replace" } | { "kind": "copy", 
/**
 * `null` for the format of the file, or JPEG when that cannot be written.
 */
format: ImageFormat | null, };

/**
 * A search that the user keeps, for example in the sidebar.
 */
export type SavedSearch = { id: string, name: string, 
/**
 * Owned by the interface.
 */
query: unknown, };

export type SavedSearches = { 
/**
 * In display order.
 */
searches: Array<SavedSearch>, };

export type SearchFilters = { 
/**
 * Search below this folder only. Folders that the user excluded are never searched, also
 * when one of them is named here: it has no results then.
 */
within: string | null, 
/**
 * Folders that are left out with everything below them, such as a read-only location when
 * looking for a folder to move to.
 */
outside: Array<string>, 
/**
 * Items that are left out themselves, such as the folder that the items to move are in.
 * What is below them is found all the same.
 */
without: Array<string>, 
/**
 * Also hidden items, and those in hidden folders. What is in `within` counts as hidden
 * only when it is so below that folder.
 */
showHidden: boolean, 
/**
 * Also items that are both hidden and system, and those in such folders. Has no effect
 * unless `show_hidden` is set.
 */
showProtected: boolean, kinds: Array<FileKind>, extensions: Array<string>, 
/**
 * Ids of tags. Items with one of them are enough; empty means any item.
 */
tags: Array<string>, 
/**
 * Ids of tags. Items with one of them are left out.
 */
withoutTags: Array<string>, modifiedAfterMs: number | null, modifiedBeforeMs: number | null, minBytes: number | null, maxBytes: number | null, };

/**
 * What was searched for, the latest first and nothing twice.
 */
export type SearchHistory = { texts: Array<string>, };

export type SearchHit = { path: string, name: string, kind: FileKind, size: number | null, modifiedMs: number | null, method: MatchMethod, highlights: Array<TextRange>, 
/**
 * Matching passage, for content search.
 */
excerpt: Excerpt | null, };

export type SearchParams = { id: QueryId, 
/**
 * What the user typed, conditions such as `ext:pdf` included. Without words, all items that
 * meet the conditions and pass the filters are found, the newest first when the order is
 * by relevance. Without conditions and filters as well, nothing is; `show_hidden` and
 * `show_protected` do not count as filters.
 */
text: string, scope: SearchScope, filters: SearchFilters, sort: SearchSort, 
/**
 * Has no effect on `SearchSort::Relevance`, which is always best first.
 */
descending: boolean, collation: ChineseCollation, 
/**
 * Leaves out this many from the start of the order. 0 unless the user scrolls further
 * down. That is a new query of the session; one with the same `within` goes on with what
 * was read of a folder outside the index, and reads it again when that was more than ten
 * seconds ago. While `more` is set, items can still move from one part of the order to
 * another, so ask for the parts on screen again when it is not.
 */
offset: number, 
/**
 * How many are returned from there on, 200 at most.
 */
limit: number, };

export type SearchProgress = { 
/**
 * Files and folders looked at so far. Their total number is unknown.
 */
items: number, 
/**
 * The folder that is being read.
 */
folder: string, };

/**
 * The answer to a query. It does not wait for what takes longer: reading a folder outside the
 * index, or looking for similar names when few match as typed. More results follow then as
 * `search.resultsChanged`, sent to the window that asked, at most five times a second, each
 * replacing the one before. Similar names come after all others, whatever the order, and so move
 * none of them. The recycle bin and what is in it are never found.
 * Results of the event can overtake the answer, which is out of date then.
 *
 * A query that is replaced or cancelled before its answer fails with `cancelled`. After that,
 * or after the answer, a replaced or cancelled query sends nothing any more.
 */
export type SearchResults = { id: QueryId, hits: Array<SearchHit>, 
/**
 * All matches, not only the ones returned.
 */
total: number, elapsedMs: number, 
/**
 * More results of this query follow. Nothing found is final only when this is false.
 */
more: boolean, 
/**
 * Some of the names or contents searched are not completely indexed yet. The same query
 * finds more once `search.indexStatusChanged` says that they are.
 */
incomplete: boolean, 
/**
 * Set while a folder outside the index is being read. `null` in the last results.
 */
reading: SearchProgress | null, 
/**
 * Folders that could not be read while this query looked through a folder outside the
 * index, for example without permission. Their items are missing.
 */
skipped: number, 
/**
 * Reading a folder outside the index stopped early; the results so far stay valid.
 */
error: ErrorInfo | null, 
/**
 * Conditions in the text that are not understood, as they were typed, such as
 * `date:soon`. They have no effect, so that nothing jumps while one is typed.
 */
ignored: Array<string>, };

export type SearchScope = "names" | "contents";

/**
 * Items without the property come last in both directions. Equal ones are sorted by name.
 */
export type SearchSort = "relevance" | "name" | "modified" | "kind" | "size";

export type SearchText = { text: string, };

/**
 * Text that logs and error messages never show.
 */
export type Secret = string;

export type SetClipboard = { items: Array<ItemRef>, effect: TransferEffect, };

export type SetFavoritesParams = { 
/**
 * In display order. What is not here is no longer a favourite.
 */
paths: Array<string>, };

export type SetFileDetails = { 
/**
 * At most 100. The interface sends more in several requests, which gives the progress and
 * lets the person stop in between.
 */
items: Array<ItemRef>, 
/**
 * Fields that are left out stay as they are.
 */
details: Array<FileDetail>, };

export type SetFolderView = { path: string, 
/**
 * `null` returns to the default.
 */
view: unknown, };

export type SetMcpEnabled = { enabled: boolean, };

export type SetNote = { path: string, 
/**
 * Empty removes the note.
 */
note: string, };

/**
 * Changes the fields of `Shortcut`; the icon and everything else stay.
 */
export type SetShortcut = { item: ItemRef, shortcut: Shortcut, };

/**
 * The view of the page that lists everything with a tag.
 */
export type SetTagViewParams = { tag: string, 
/**
 * `null` returns to the default.
 */
view: unknown, };

export type SetViewParams = { listing: ListingId, view: ViewSpec, };

export type SettingsChanged = { values: Record<string, unknown>, reset: Array<string>, };

export type SettingsFile = { path: string, };

export type SettingsKeys = { 
/**
 * Keys to reset to their defaults. Empty resets everything, also how long history is kept,
 * so that older records are deleted. The interface therefore names the keys.
 */
keys: Array<string>, };

/**
 * Keys are `<module>.<name>`; values are JSON. Unknown keys are kept, so an older version
 * does not lose what a newer one stored.
 */
export type SettingsMap = { values: Record<string, unknown>, };

export type Sheet = { name: string, 
/**
 * Up to the last ones with contents.
 */
rows: number, columns: number, };

export type SheetCell = { 
/**
 * As the program shows it.
 */
text: string, 
/**
 * For the sum of a selection.
 */
number: number | null, };

export type SheetCells = { rows: Array<Array<SheetCell>>, };

/**
 * Part of a sheet, at most 200 rows and 50 columns. Here and in the other queries, less is
 * returned when more was asked for, and nothing beyond the end.
 */
export type SheetQuery = { item: ItemRef, version: string, 
/**
 * Position in `Preview::Sheets`, from 0, like the next two.
 */
sheet: number, firstRow: number, firstColumn: number, rows: number, columns: number, request: number, };

export type ShellItem = { item: ItemRef, };

export type ShellItems = { items: Array<ItemRef>, };

export type ShellMenu = { 
/**
 * Valid until the next `shell.menu`.
 */
menu: number, verbs: Array<ShellVerb>, };

export type ShellPaths = { paths: Array<string>, };

/**
 * An entry added by other applications to the Windows context menu.
 */
export type ShellVerb = { id: number, label: string, 
/**
 * PNG as a data URL.
 */
icon: string | null, enabled: boolean, children: Array<ShellVerb>, };

/**
 * Contents of a `.lnk` file.
 */
export type Shortcut = { 
/**
 * Empty when it points at something that is not a file, such as a setting. Setting it to
 * empty keeps the target as it is.
 */
target: string, arguments: string, startIn: string, comment: string, window: ShortcutWindow, };

export type ShortcutWindow = "normal" | "minimized" | "maximized";

/**
 * Shows the complete menu of Windows.
 */
export type ShowSystemMenu = { 
/**
 * As in `MenuParams`.
 */
items: Array<ItemRef>, folder: string | null, 
/**
 * CSS pixels.
 */
x: number, y: number, };

export type Side = "left" | "right";

export type SizeRange = "small" | "medium" | "large" | "huge" | "unknown";

export type SkipFailures = { task: TaskId, 
/**
 * `ItemFailure::id`; those that are no longer there are passed over. An empty list is an
 * `invalidRequest`.
 */
failures: Array<number>, };

export type SortKey = "name" | "modified" | "created" | "size" | "kind" | "tag";

/**
 * A piece of text in one style.
 */
export type Span = { text: string, bold: boolean, italic: boolean, underline: boolean, strike: boolean, code: boolean, 
/**
 * Address on the web. Links to anything else are left out.
 */
link: string | null, };

/**
 * The speed of an operation since it began.
 */
export type SpeedHistory = { 
/**
 * In the order of `done_bytes`, at most 200, spread evenly.
 */
points: Array<SpeedPoint>, };

/**
 * One limit for all transfers together, kept until it is changed.
 */
export type SpeedLimit = { 
/**
 * `null` means no limit.
 */
bytesPerSecond: number | null, };

export type SpeedPoint = { doneBytes: number, bytesPerSecond: number, };

/**
 * Counts items with everything inside. Answered at once; `shell.measured` follows.
 */
export type StartMeasure = { 
/**
 * Number chosen by the interface, unique in the window.
 */
measure: number, items: Array<ItemRef>, };

export type StartOperation = { operation: Operation, origin: Origin, };

export type StopMeasure = { measure: number, };

export type StopReceive = { receive: number, };

export type Subtitles = { 
/**
 * Of the file beside the video, or the language of a track inside.
 */
name: string, language: string | null, cues: number, 
/**
 * WebVTT, for `<track>`.
 */
url: string, };

export type SuggestParams = { item: ItemRef, 
/**
 * Its turns and flips are kept, everything else is suggested anew.
 */
edit: ImageEdit, request: number, };

export type SummaryPoint = { text: string, pages: string | null, };

export type SyncChange = { 
/**
 * As it was received. A folder stands for everything inside.
 */
difference: Difference, 
/**
 * The side that is changed.
 */
to: Side, 
/**
 * The user has agreed to lose the file that this change replaces if the recycle bin does not
 * take it, see `Conflict::replaced_is_kept`. With `false`, such a file is not replaced, and
 * the change fails with `noRecycleBin`. A file that the bin takes goes there in any case.
 */
replaceForGood: boolean, };

/**
 * What Windows or an installed application does with items, in its own window.
 */
export type SystemAction = "chooseApp" | "runAsAdministrator" | "runAsOtherUser" | "print" | "setAsWallpaper" | "installFont" | "pinToStart" | "pinToTaskbar" | "mount" | "burnImage" | "openTerminal" | "openTerminalAsAdministrator" | "formatDrive" | "checkDrive";

export type SystemActions = { actions: Array<SystemAction>, 
/**
 * `shell.eject` applies: the only item is a removable drive, a mounted image or its file.
 */
canEject: boolean, };

export type SystemMenuClosed = { command: MenuCommand | null, };

export type SystemPage = "general" | "security";

export type SystemProperties = { items: Array<ItemRef>, page: SystemPage, };

/**
 * A tab from another window. It arrives after the window has come to the front.
 */
export type TabReceived = { tab: unknown, 
/**
 * CSS pixels, when it was dropped with the pointer.
 */
at: Point | null, };

export type TabTarget = { "kind": "newWindow" } | { "kind": "window", id: number, } | { "kind": "pointer" };

export type Tag = { id: string, name: string, color: TagColor, 
/**
 * Whether the sidebar shows it.
 */
sidebar: boolean, };

/**
 * Answer of the commands that change tags or what has them.
 */
export type TagChange = { 
/**
 * For `library.revertTags`, also after a restart: for as long as `settings.historyDays`
 * says, or until `library.clearTagChanges`. `null` when nothing changed.
 */
change: string | null, };

export type TagColor = "amber" | "green" | "rose" | "blue" | "violet" | "gray";

export type TagList = { 
/**
 * In display order.
 */
tags: Array<Tag>, };

export type TagParams = { tag: string, };

/**
 * What has a tag, also items that are not there now.
 */
export type TagUse = { tag: string, items: number, 
/**
 * How many different folders the items are in.
 */
folders: number, 
/**
 * Up to two of these folders, the one with the most items first.
 */
mainFolders: Array<string>, 
/**
 * Up to three items that got the tag last, the latest first.
 */
latest: Array<TaggedItem>, };

export type TagUses = { 
/**
 * Every tag, in display order.
 */
tags: Array<TagUse>, };

export type TaggedItem = { path: string, 
/**
 * By the extension; `folder` for what was a folder when it got the tag.
 */
kind: FileKind, taggedMs: number, };

export type TaggedItems = { 
/**
 * All of them, also those that are not there now. Sizes, dates and whether an item is
 * there come from `browse.itemDetails`.
 */
items: Array<ItemRecord>, 
/**
 * Set by `library.setTagView`.
 */
view: unknown, };

export type TargetNames = { 
/**
 * Same order as the request: whether something else has the name of the item in the
 * target. `false` for an item that is there itself. Among several of the chosen items with
 * the same name, `true` for all but the first.
 */
taken: Array<boolean>, };

/**
 * A long-running piece of work that reports progress and can be cancelled.
 */
export type TaskId = number;

export type TaskParams = { task: TaskId, };

export type TextLine = { text: string, area: Area, 
/**
 * Clockwise, in degrees, around the top left corner of the area; 0 for ordinary text.
 */
angle: number, };

export type TextMatch = { candidate: number, method: MatchMethod, highlights: Array<TextRange>, };

export type TextMatches = { 
/**
 * Best first.
 */
matches: Array<TextMatch>, };

/**
 * Half-open range in UTF-16 units, which is how JavaScript indexes strings.
 */
export type TextRange = { start: number, end: number, };

export type TransferEffect = "copy" | "move" | "link";

export type TransferOptions = { 
/**
 * Reads every copied file again and compares it with the original, before it replaces
 * anything. A copy that differs is removed and fails with `verificationFailed`.
 */
verify: boolean, 
/**
 * Decides conflicts in advance, within the limits of `ResolveConflicts::rest`. `null`
 * asks. A file that `replace` or `keepNewer` would delete for good is always asked about,
 * see `Conflict::replaced_is_kept`. Concerns the names in the first target only, see
 * `ops.changeTarget`.
 */
onConflict: Resolution | null, };

export type UpdateStatus = { "state": "idle" } | { "state": "checking" } | { "state": "latest", checkedMs: number, } | { "state": "available", version: string, } | { "state": "downloading", version: string, percent: number, } | { "state": "ready", version: string, } | { "state": "checkFailed" } | { "state": "installFailed", version: string, } | { "state": "managed" };

/**
 * An earlier state of a file or folder, kept by Windows.
 */
export type Version = { 
/**
 * Can be opened, and copied with `ops`, like any other path. It cannot be changed.
 */
path: string, 
/**
 * Name of the item. File history adds a time to the name in `path`, so a restored copy
 * must be given this one.
 */
name: string, takenMs: number, modifiedMs: number, 
/**
 * `null` for folders.
 */
size: number | null, };

export type Versions = { 
/**
 * Newest first. States that are equal to a newer one are left out.
 */
versions: Array<Version>, };

/**
 * Rows must meet every condition that is set.
 */
export type ViewSpec = { sort: SortKey, descending: boolean, foldersFirst: boolean, 
/**
 * Groups come first in the row order, `folders_first` and `sort` apply inside them.
 */
group: GroupKey | null, showHidden: boolean, 
/**
 * Also items that are both hidden and system.
 */
showProtected: boolean, collation: ChineseCollation, 
/**
 * Text typed to filter the folder; matched like a search, pinyin included.
 */
filter: string, 
/**
 * Only these kinds. Empty means all.
 */
kinds: Array<FileKind>, 
/**
 * Only items with at least one of these tag identifiers. Empty means all.
 */
tags: Array<string>, modifiedAfterMs: number | null, modifiedBeforeMs: number | null, };

/**
 * Size and address of a picture; enough to lay out a gallery before decoding anything.
 */
export type VisualInfo = { 
/**
 * `null` when the item has no picture; the interface draws its type icon.
 */
url: string | null, 
/**
 * After applying the orientation stored in the file. When only a thumbnail is at hand, as
 * for a file in the cloud, just the proportions are right: see `approximate`.
 */
width: number, height: number, durationMs: number | null, 
/**
 * Width and height are those of a thumbnail and not to be shown as the size.
 */
approximate: boolean, };

export type Visuals = { 
/**
 * Same order as the request.
 */
items: Array<VisualInfo>, };

export type VisualsParams = { 
/**
 * At most 200.
 */
items: Array<ItemRef>, request: number, };

export type Waveform = { 
/**
 * Loudest value in equal parts of the duration, 0 to 1. 400 of them.
 */
peaks: Array<number>, };

export type WindowAction = "minimize" | "toggleMaximize" | "toggleFullscreen" | "close" | "ready" | "beginDrag";

export type WindowActionParams = { action: WindowAction, };

/**
 * Tabs and places as the interface describes them. The host stores this together with the
 * position of the window and does not look inside.
 */
export type WindowSession = { session: unknown, };

/**
 * What a page shows when it loads: in a new window, and again after WebView2 had to restart.
 */
export type WindowStart = { 
/**
 * What to restore: the last `app.saveSession` of this window when its page loads again,
 * that of the previous run in the first windows of a new one, or a tab that was moved here.
 * Whether the previous run is restored is a setting that the host has applied already.
 * `null` when there is nothing.
 */
session: unknown, 
/**
 * A folder to show: in a further tab after the session, or in the only tab without one.
 * The start page appears only when both are `null`. Not repeated when the page loads again.
 */
open: OpenRequested | null, 
/**
 * Later changes arrive as `app.windowStateChanged`.
 */
state: WindowStateChanged, };

export type WindowStateChanged = { maximized: boolean, fullscreen: boolean, focused: boolean, };

export interface Commands {
  "app.getInfo": { params: Empty; result: AppInfo };
  "app.windowAction": { params: WindowActionParams; result: Empty };
  "app.openWindow": { params: OpenWindowParams; result: Empty };
  "app.start": { params: Empty; result: WindowStart };
  "app.saveSession": { params: WindowSession; result: Empty };
  "app.windows": { params: Empty; result: OpenWindows };
  "app.moveTab": { params: MoveTab; result: Empty };
  "app.setMaximizeButton": { params: MaximizeButton; result: Empty };
  "app.updateStatus": { params: Empty; result: UpdateStatus };
  "app.checkForUpdate": { params: Empty; result: UpdateStatus };
  "app.downloadUpdate": { params: Empty; result: UpdateStatus };
  "app.installUpdate": { params: Empty; result: Empty };
  "app.recordPerf": { params: PerfMarks; result: Empty };
  "settings.get": { params: Empty; result: SettingsMap };
  "settings.set": { params: SettingsMap; result: Empty };
  "settings.reset": { params: SettingsKeys; result: Empty };
  "settings.export": { params: SettingsFile; result: Empty };
  "settings.import": { params: SettingsFile; result: SettingsMap };
  "browse.open": { params: OpenListingParams; result: ListingOpened };
  "browse.setView": { params: SetViewParams; result: Empty };
  "browse.refresh": { params: ListingParams; result: Empty };
  "browse.stop": { params: ListingParams; result: Empty };
  "browse.close": { params: ListingParams; result: Empty };
  "browse.locations": { params: Empty; result: Locations };
  "browse.itemPaths": { params: ItemsParams; result: PathsParams };
  "browse.itemDetails": { params: PathsParams; result: ItemDetailsList };
  "browse.measure": { params: MeasureItems; result: Measured };
  "browse.stopMeasure": { params: MeasureParams; result: Empty };
  "browse.clearCached": { params: Empty; result: Empty };
  "browse.folderSummary": { params: PathParams; result: FolderSummary };
  "browse.suggestPaths": { params: PathParams; result: PathSuggestions };
  "ops.start": { params: StartOperation; result: TaskParams };
  "ops.pause": { params: TaskParams; result: Empty };
  "ops.resume": { params: TaskParams; result: Empty };
  "ops.cancel": { params: TaskParams; result: Empty };
  "ops.failures": { params: FailuresQuery; result: Failures };
  "ops.retryFailed": { params: RetryFailures; result: Empty };
  "ops.skipFailed": { params: SkipFailures; result: Empty };
  "ops.retryElevated": { params: RetryFailures; result: Empty };
  "ops.changeTarget": { params: ChangeTarget; result: Empty };
  "ops.resolve": { params: ResolveConflicts; result: Empty };
  "ops.list": { params: Empty; result: OperationList };
  "ops.speedHistory": { params: TaskParams; result: SpeedHistory };
  "ops.speedLimit": { params: Empty; result: SpeedLimit };
  "ops.setSpeedLimit": { params: SpeedLimit; result: Empty };
  "ops.blockers": { params: BlockersParams; result: Blockers };
  "ops.checkRename": { params: CheckRename; result: RenameProblems };
  "ops.checkTarget": { params: CheckTarget; result: TargetNames };
  "ops.undo": { params: Empty; result: TaskParams };
  "ops.undoEntry": { params: JournalEntryParams; result: TaskParams };
  "ops.redo": { params: Empty; result: TaskParams };
  "ops.recycleBins": { params: Empty; result: RecycleBins };
  "ops.recycled": { params: RecycledQuery; result: RecycledItems };
  "ops.readProtected": { params: ProtectedFolder; result: ProtectedEntries };
  "ops.journal": { params: JournalQuery; result: Journal };
  "ops.journalChanges": { params: JournalChangesQuery; result: JournalChanges };
  "ops.clearJournal": { params: Empty; result: Empty };
  "ops.clearTransfers": { params: Empty; result: Empty };
  "search.query": { params: SearchParams; result: SearchResults };
  "search.cancel": { params: QueryId; result: Empty };
  "search.matchTexts": { params: MatchTexts; result: TextMatches };
  "search.highlightListing": { params: ListingHighlights; result: Highlights };
  "search.readings": { params: ReadingParams; result: Readings };
  "search.indexStatus": { params: Empty; result: IndexStatus };
  "search.setLocations": { params: IndexLocations; result: Empty };
  "search.estimateIndexing": { params: EstimateParams; result: IndexEstimates };
  "search.rebuild": { params: RebuildParams; result: Empty };
  "search.pauseIndexing": { params: IndexPause; result: Empty };
  "media.visuals": { params: VisualsParams; result: Visuals };
  "media.release": { params: ReleaseParams; result: Empty };
  "media.preview": { params: PreviewParams; result: Previewed };
  "media.cancelPreview": { params: PreviewRequest; result: Empty };
  "media.richText": { params: RichTextQuery; result: RichText };
  "media.sheetCells": { params: SheetQuery; result: SheetCells };
  "media.archiveEntries": { params: ArchiveQuery; result: ArchiveEntries };
  "media.pageText": { params: PageParams; result: PageText };
  "media.findInPages": { params: FindParams; result: Matches };
  "media.waveform": { params: PreviewParams; result: Waveform };
  "media.keyFrames": { params: PreviewParams; result: KeyFrames };
  "media.histogram": { params: HistogramParams; result: Histogram };
  "media.extractText": { params: ExtractTextParams; result: ExtractedText };
  "media.cancelExtraction": { params: Extraction; result: Empty };
  "media.properties": { params: PropertiesParams; result: PropertiesOfItems };
  "media.applyEdit": { params: ApplyImageEdit; result: EditTask };
  "media.convert": { params: ConvertImages; result: EditTask };
  "media.cancelEdit": { params: EditTask; result: Empty };
  "media.editResults": { params: EditResultsQuery; result: EditResults };
  "media.undoEdit": { params: EditTask; result: EditTask };
  "media.suggestEdit": { params: SuggestParams; result: EditSuggestion };
  "media.editFrame": { params: EditFrameParams; result: EditFrame };
  "media.restoreOriginal": { params: RestoreOriginals; result: EditTask };
  "media.cacheInfo": { params: Empty; result: CacheInfo };
  "media.clearCache": { params: Empty; result: CacheInfo };
  "library.tags": { params: Empty; result: TagList };
  "library.setTags": { params: TagList; result: TagChange };
  "library.deleteTag": { params: TagParams; result: TagChange };
  "library.mergeTags": { params: MergeTagsParams; result: TagChange };
  "library.assignTags": { params: AssignTags; result: TagChange };
  "library.revertTags": { params: RevertTagsParams; result: Empty };
  "library.clearTagChanges": { params: Empty; result: Empty };
  "library.tagUses": { params: Empty; result: TagUses };
  "library.tagged": { params: TagParams; result: TaggedItems };
  "library.setTagView": { params: SetTagViewParams; result: Empty };
  "library.records": { params: PathsParams; result: ItemRecords };
  "library.folderRecords": { params: PathParams; result: ItemRecords };
  "library.setNote": { params: SetNote; result: Empty };
  "library.setFolderView": { params: SetFolderView; result: Empty };
  "library.clearFolderViews": { params: Empty; result: Empty };
  "library.favorites": { params: Empty; result: Favorites };
  "library.setFavorites": { params: SetFavoritesParams; result: Empty };
  "library.recent": { params: RecentItemsQuery; result: RecentItems };
  "library.recordOpened": { params: PathsParams; result: Empty };
  "library.forgetRecent": { params: PathsParams; result: ForgottenRecent };
  "library.restoreRecent": { params: RestoreRecentParams; result: Empty };
  "library.clearRecent": { params: ClearRecentParams; result: Empty };
  "library.recentDestinations": { params: RecentQuery; result: RecentDestinations };
  "library.frequent": { params: RecentQuery; result: RecentItems };
  "library.hiddenFolders": { params: Empty; result: HiddenFolders };
  "library.setHiddenFolders": { params: HiddenFolders; result: Empty };
  "library.savedSearches": { params: Empty; result: SavedSearches };
  "library.setSavedSearches": { params: SavedSearches; result: Empty };
  "library.searchHistory": { params: RecentQuery; result: SearchHistory };
  "library.recordSearch": { params: SearchText; result: Empty };
  "library.forgetSearch": { params: SearchText; result: Empty };
  "library.clearSearchHistory": { params: Empty; result: Empty };
  "shell.open": { params: OpenItems; result: Empty };
  "shell.openWithApps": { params: ShellItems; result: OpenWithApps };
  "shell.showInExplorer": { params: ShellItems; result: Empty };
  "shell.systemProperties": { params: SystemProperties; result: Empty };
  "shell.systemActions": { params: ShellItems; result: SystemActions };
  "shell.performAction": { params: PerformAction; result: ActionDone };
  "shell.setClipboard": { params: SetClipboard; result: Empty };
  "shell.setClipboardText": { params: ClipboardText; result: Empty };
  "shell.clipboard": { params: Empty; result: ClipboardFiles };
  "shell.receiveFiles": { params: ReceiveFiles; result: Empty };
  "shell.stopReceive": { params: StopReceive; result: Empty };
  "shell.finishPaste": { params: PasteFinished; result: Empty };
  "shell.beginDrag": { params: BeginDrag; result: DragEnded };
  "shell.setDropTarget": { params: DropTarget; result: Empty };
  "shell.menu": { params: MenuParams; result: ShellMenu };
  "shell.invokeVerb": { params: InvokeVerb; result: Empty };
  "shell.showSystemMenu": { params: ShowSystemMenu; result: SystemMenuClosed };
  "shell.share": { params: ShellItems; result: Empty };
  "shell.integration": { params: Empty; result: Integration };
  "shell.setIntegration": { params: Integration; result: Integration };
  "shell.globalShortcut": { params: Empty; result: GlobalShortcutState };
  "shell.setGlobalShortcut": { params: GlobalShortcut; result: Empty };
  "shell.pick": { params: PickParams; result: Picked };
  "shell.notify": { params: Notification; result: Empty };
  "shell.mapDrive": { params: MapDrive; result: Picked };
  "shell.disconnectDrive": { params: DisconnectDrive; result: Empty };
  "shell.eject": { params: EjectDrive; result: EjectResult };
  "shell.renameDrive": { params: RenameDrive; result: Empty };
  "shell.quickAccess": { params: Empty; result: ShellPaths };
  "shell.facts": { params: ShellItems; result: ItemFacts };
  "shell.measure": { params: StartMeasure; result: Empty };
  "shell.stopMeasure": { params: StopMeasure; result: Empty };
  "shell.placePreview": { params: PlacePreview; result: Empty };
  "shell.newFileTypes": { params: Empty; result: NewFileTypes };
  "shell.permissions": { params: ShellItem; result: Permissions };
  "shell.versions": { params: ShellItem; result: Versions };
  "shell.fileDetails": { params: ShellItems; result: FileDetails };
  "shell.setFileDetails": { params: SetFileDetails; result: DetailFailures };
  "shell.shortcut": { params: ShellItem; result: Shortcut };
  "shell.setShortcut": { params: SetShortcut; result: Empty };
  "ai.status": { params: Empty; result: AiStatus };
  "ai.installLocal": { params: Empty; result: Empty };
  "ai.removeLocal": { params: Empty; result: Empty };
  "ai.setCloud": { params: CloudCredentials; result: AiStatus };
  "ai.removeCloud": { params: Empty; result: AiStatus };
  "ai.ask": { params: AiRequest; result: AiTask };
  "ai.cancel": { params: AiTask; result: Empty };
  "ai.apply": { params: ApplyPlan; result: AiTask };
  "mcp.status": { params: Empty; result: McpStatus };
  "mcp.setEnabled": { params: SetMcpEnabled; result: McpStatus };
  "mcp.updateClient": { params: McpClient; result: McpStatus };
  "mcp.removeClient": { params: McpClientParams; result: McpStatus };
  "mcp.answer": { params: McpAnswer; result: Empty };
}

export interface Events {
  "app.windowStateChanged": WindowStateChanged;
  "app.environmentChanged": EnvironmentChanged;
  "app.openRequested": OpenRequested;
  "app.tabReceived": TabReceived;
  "app.maximizeButtonChanged": MaximizeButtonState;
  "app.updateStatusChanged": UpdateStatus;
  "settings.changed": SettingsChanged;
  "browse.progress": ListingProgress;
  "browse.groups": ListingGroups;
  "browse.sourceChanged": ListingSource;
  "browse.measureProgress": Measured;
  "browse.locationsChanged": Locations;
  "ops.statusChanged": OperationStatus;
  "ops.itemsChanged": ItemsChanged;
  "ops.checksums": Checksums;
  "ops.differences": Differences;
  "ops.recycleBinChanged": RecycleBinChanged;
  "search.resultsChanged": SearchResults;
  "search.indexStatusChanged": IndexStatus;
  "media.editProgress": EditProgress;
  "library.changed": LibraryChanged;
  "shell.dragOver": DragOver;
  "shell.clipboardChanged": ClipboardFiles;
  "shell.notificationActivated": NotificationActivated;
  "shell.globalShortcutPressed": GlobalShortcutPressed;
  "shell.driveRemoval": DriveRemoval;
  "shell.measured": Measured;
  "shell.received": Received;
  "ai.statusChanged": AiStatus;
  "ai.progress": AiProgress;
  "mcp.statusChanged": McpStatus;
  "mcp.approvalRequested": McpApproval;
}
