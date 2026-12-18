---
title: Board
description: One card per asset, moving from Concept to Ship, plus a dense list layout and a switcher for projects.
sidebar:
  label: Board
---

The Board follows each asset through the stages: Concept, Refs, 3D model, Blender, Web and Ship. A card shows where the asset stands: queued, generating, waiting for your model, or done.

## Bringing your own concept art

Drop PNG, JPEG or WebP images on the Concept column, with or without cards in it, or click the drop zone on an empty Board. They become a Lab direction named after the first file, and a card of that name at Concept, so you star, pick and cut them in the Lab like generated images. Send picks to Refs asks what the asset is and moves that card up. Another drop with the same name adds to that direction and overwrites nothing. Maquette reads each file's first bytes, so the extension does not matter. A file that is not one of these images or is over 50 MB stops the whole import before anything is copied, and the message names it. A damaged image still imports and shows as a broken tile. A drop takes up to 50 images and 512 MB.

## 3D quick view

To look at one model without leaving the Board, open **Inspect 3D model** in a card's menu. A modal shows the newest version on the same studio preview the Inbox uses, with Shaded, Wireframe, UV and, for a rigged model, Bones, plus a turntable, orbit and zoom, and the version, triangles and size. **Open in Inspector** closes it and jumps to that version in the Compare tab. A model the project has not added yet says so instead of opening. Escape closes it. The Library opens the same view from a card's picture, and the Inbox from its preview.

## Layout

Board layout in the header switches between the stage columns and a list. The list has one dense row per asset: its picture, kind, stage, newest version, triangles, size, status and last change. The size is the shipped build once Compress ran, otherwise the model file, marked source.

A column heading sorts by it, and again flips the order. The stage filter and the search narrow the rows. The layout, sort, filter and search are remembered per project on this machine.

## Selecting and sending

Tick the boxes on cards (Shift selects a range) and press Send to 3D in the selection bar to send several assets in one batch. Splitting a model into parts on Tripo or Meshy is a send too: it waits in the same Sends list, under the same approval for agents, and its credits show in the Credits sheet (see [Parts](/docs/views/parts/#split-on-tripo-or-meshy)). With a row focused in the list, the arrow keys move, Shift and an arrow extends the selection, Space ticks the row and Enter opens its menu. See all [keyboard shortcuts](/docs/views/shortcuts/).

**Tripo Studio** is a fourth way to send, next to Tripo, Meshy and By hand: the model is made on your Tripo Studio subscription by an agent that has the Tripo Studio MCP connected (see the `maquette-tripo-studio-round` [skill](/docs/agents/skills/)). The send waits for an agent to claim it, shows each Studio step as the agent reports it, and lands in the Inbox like any other model. Cancel reaches the agent on its next report, which then cancels its Studio tasks; a task Studio already finished is spent.

A card's menu is grouped as Make, Asset and Move, with Remove last. It has Send to 3D, Refs and views, Real size and fix-ups, Rename, Copy to project and Add a model file as the next version, which copies a `.glb`, `.gltf`, `.fbx` or `.obj` you fixed yourself into the inbox for that asset (see [Inbox](/docs/views/inbox/#downloads-from-by-hand-sends)). Rename changes only the name on the card: the asset's id, files and versions keep their names. Copy to project copies the asset with its refs, every model version, thumbnails and finished sends, and leaves the original where it is. Inspect 3D model opens the newest version in a 3D quick view over the Board, the same preview as the Inbox: drag to orbit, scroll to zoom, Shaded, Wireframe, UV and (for a rigged model) Bones, with the version, triangles and size, and Open in Inspector for the full Compare tab. Escape or a click outside closes it. Like Add to library and Open in Blender, it shows only once the asset has a model, and Fix in rig doctor is left out for a model known to have no joints. A card waiting for a By hand model has the same items, led by a By hand group for bringing it in. A right-click on a card opens the same menu as its dots. Remove from project, the last item, takes the asset off the Board (Remove... does the same for selected cards). Its files and settings move to the workspace trash, nothing is deleted, and **Removed** in the Board's ... menu puts it back. Sends waiting for a model are stopped first; an asset whose model is being made right now is refused until it is done.

## Refs and views

Refs and views... on a card opens the asset's refs sheet. **Add refs** there takes an image already in `refs/`, or copies new ones in with **Choose from disk**, under the same limits as a Concept drop. A file there is never replaced: the same image is reused, and a different one of that name is kept beside it as `front-2.png`; on a card with no front the first becomes its front. Each ref shows one view of the object: Front, Left, Back, Right or Other. The four view slots sit in send order with a count (1 of 4 views), and the Other tray keeps refs that stay with the asset but never go as views. The chip on an image changes its view; picking a view another ref holds swaps the two. Tags save at once, on the asset in `project.json`, never in the file names. Add refs takes any image already in `refs/`, and Leave out of the refs drops one from the asset while the file stays.

An asset nobody tagged reads its views from the order its refs always went in (its Lab picks, else the files named after it): the first is the front, then left, back and right, and any more are other. Sends behave as before until a tag changes.

A send carries the view slots front first, then left, back and right, skipping an empty one, and leaves Other refs home even when they are picked. Tripo's multi-view gets each image as its view, gaps allowed. By hand folders name the images by view: `front.png`, `left.png`, `back.png`, `right.png`, and a By hand Tripo card with more than the front asks for Multiview to 3D with each image in the slot of its view.

**Make the other views** draws the missing views from the front with Codex, the same jobs and lane as the [Lab](/docs/views/lab/): tick the views (empty ones are ticked, a filled one draws again only when ticked), pick 1 to 4 images per view, whether the project's style board goes along and, if you like, notes for every view (the sword in the left hand). Each image is one Codex job, started by the Draw button like any Lab brief. The candidates come back per view in the sheet and in the Lab direction "<asset> views"; **Use as Left** copies one into `refs/` and into its slot. When the slot is filled the button reads **Replace Left**: the old ref leaves the asset and moves to `refs/originals/`, kept, unless another asset or a send still uses it, in which case its file stays in `refs/`.

**Clean background** (on an image's chip) makes a copy with the object kept and the clutter cleared, on studio grey or transparent, optionally centered and padded to a square. It invents nothing the frame cut off unless Draw what the frame cut off is on. The sheet lists what the copy keeps (the object, the original file, the room around it) and what it removes (the clutter, the background, and the cut off edge when Draw what the frame cut off is on), and shows the original and the copy side by side; **Use the clean copy** puts the copy in the ref's place with the same view and moves the original to `refs/originals/`, kept. **Keep the original** changes nothing.

## Weak ref warnings

Send to 3D and the batch panel check the picked refs before any credit is spent, on this machine, with nothing sent anywhere:

- **Small**: the image's short side is under 512 px.
- **Crops the object**: the object touches a frame edge.
- **Busy background**: the background around the object is not plain.
- **One view only**: multi-view is on but one image goes.
- **Looks different from the front**: a side or the back does not match the front in its main colours (a small colour count of the object, with the background left out, by hue so softer light still matches) or its proportions (how tall the object stands in the frame; for the back also its height to width, since a side shows the depth and may be narrower or wider). The warning says which, for example "Back looks different from the front: its colours do not match". It only says the views look different: light or a redraw can do that too. Skipped on a busy background, and proportions are skipped when the object is cropped.

The pixel checks read PNG refs; a JPEG or WebP gets the size check only. Each warning offers its fix: Clean background, Make the other views (both open the refs sheet, Make the other views draws a view that looks different again from the front) or Leave out this image. Warnings never block Send. The footer counts them next to the cost (2 ref warnings), each image carries its own flag, and the batch panel gives each asset a line (or Refs look good), a banner with Show only these, and repeats the count in its approval: "2 assets go with ref warnings."

An asset that already has a model, for example one it got from the library, also gets a note above the settings: "Stone well already has a model (v1, from the library entry stone-well). This send makes v2; the library entry is not changed." It is not a ref warning, is not counted and never blocks Send. In the batch panel each such asset carries the same note. To put the new model in the library, use Add to library afterwards: it becomes the entry's next version, not a second entry.

**Add** adds an asset; the arrow beside it lists the other ways in: Import models on a game project, and **Built asset**, a model a Blender script in the project makes. A built asset's card is rendered in [the page light](/docs/pipeline/page-light/), so its colours read as they will on the page; every other card keeps the studio look. **Sends** shows while something is in flight, with the number of sends, each counted once. It turns clay when a send waits on you (a model to make, a send to approve), and a dot marks a failed one. It opens the Sends list, or the By hand checklist of sends waiting for a model from the provider's site when only By hand sends are under way; with both kinds, the two lists are tabs. The checklist lists batches with a model still waiting first, and a batch counts only the sends that were not stopped. The bright button follows the project: Run pipeline once it has a model, Add before that. The **...** menu has **Export pack**, which opens over the Board and writes every accepted model of the project as one pack for another engine, checked in Blender (see [Export packs](/docs/views/library/#export-packs)), Render previews when a model has none, **All sends** for the Sends list with nothing in flight, finished sends and Credits included, and **Removed** with its count while the trash holds assets (a small dot on the menu says so). A send there closes on its own once its asset gets a model another way (the Inbox, the library), also for a model that came in while Maquette was closed.

## A built asset in place of another model

When a script builds a cleaner version of a model that already stands in the scene (a generated scan that looks scratched up close, say), add it as a built asset, get it right, then open **Use in place of a model** in its card menu, or **Replace with a built asset** on the other card, and pick the model it replaces. A sheet shows both models side by side before anything changes: the file names, triangles and bytes, how big each stands, the old and new bounds, and what happens to every setting.

- **The asset keeps its id.** Its place in the layout, the camera stops and path ends that name it, its object states, its ship choice and file name (or its game file) all stay. The built model comes in as its next version and the older versions stay as history, so the next run builds, bakes and ships it like any other built piece, Ship writes the new file name by itself, and a later run cannot bring the old model back.
- **The real size carries over.** It is a measure ("30 cm on its longest side"), so the built model is scaled to it from its own bounds and never twice. The sheet says by how much: about 1 for a model its script builds at real size.
- **What repaired the old model is taken off.** Its fix-ups, Skip the bake, Pad texture edges and material tweaks give way to the built asset's own, so the built model bakes. Compression presets stay with their model file, so the new file starts on the defaults. Part names carry over where the built model has a part of that name.
- **Nothing is aligned.** The layout keeps the position, turn and scale, so build the model facing the way the old one stood and around the same origin. The sheet warns when the size, the proportions or the middle differ.
- **Nothing is dropped.** A state, trigger or clip choice that names a part or clip the built model lacks stays in the layout and is listed, and works again once the script names a part that way.

The built asset's own card goes to Recently removed. **Bring back the old model** in the replaced card's menu undoes it: the old model is current again with its real size, fix-ups and tweaks, a locked character row goes back to it, the built asset's card comes back, and the versions added since move to the workspace trash. The sheet names any of those versions that did not come from the script (a model accepted from the Inbox, say); an agent cannot undo then. Until a run that builds and ships into the project's own repo has written the swap, the Ship view names it with both files and their numbers, and so does the Ship approval card when a run waits on one. An undo after that run is named the same way until the next such run. A game project works the same way, and the built model exports to the same game file.

## Projects

The project switcher at the top of the rail (Cmd+P on macOS, Ctrl+P on Windows) lists projects with their picture, template, asset count and age. A search field shows once there are more than six. The menu also has **Remove <name>** and **Removed projects** (see [Settings](/docs/views/settings/#this-project)). Switching starts every view of the new project clean. Runs, Lab images and provider jobs keep going in the project they belong to. The Inbox is shared by the whole workspace.

## Next step

A strip under the header says what the project is waiting on, in one sentence with one button: a missing Blender, models in the Inbox, refs with no model, a card with no refs or picture, a first run, or a repo to ship to. The Inbox part counts only models of the open project: sent from it or aimed at its cards, and loose models only when the project has cards. An empty project never shows another project's Inbox. It stays quiet during a run and once nothing waits on you. Dismissing a step applies to this project and shows the next waiting step, if any. It stays away until it changes: a new failed run, more models in the Inbox, another asset at Refs, or Blender trouble that went away and came back.
