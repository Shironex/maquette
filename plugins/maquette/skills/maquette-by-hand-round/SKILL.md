---
name: maquette-by-hand-round
description: Send assets to Tripo or Meshy BY HAND (a handoff folder, the person runs the provider's website) and land the downloaded models in Maquette. Use when asked to send refs to 3D, prepare a handoff, check what is waiting for a model, match downloads to assets, accept inbox models, read inbox checks, add a model to the library or redo a bad generation. Not for concept images (maquette-lab-round).
---

# Maquette by hand round

By hand means the person makes the model on the provider's website from the images and settings
card Maquette wrote, and exports a GLB. This skill writes the handoffs, then lands the downloads.
Tools are Maquette MCP tools (`/docs/agents/mcp-tools/`).

## Before you start

Call `get_started` first. It says whether a workspace is open, which tools work, which keys are saved
(true or false, never a value), every project with its stage, the gates only a person can pass, and
a `next` list; it is short, and `detail: true` gives every row and gate. No project to work in: `create_project` (`target` is `website` or `game`) makes one and spends nothing. No tool removes a project; a removed project's id fails with not-found, and only a person restores it. If the Maquette
tools fail with `ECONNREFUSED`, the app is closed or its server is off: ask the person to open
Maquette and turn the server on in Settings > Agents. An error names its `code`, and `fix` and
`tryTool` when they help; `personOnly` means ask the person instead of trying again.
Settings > Agents can turn tool groups off, all but start and project: their tools are missing from
your list (or answer code `group-off`), and `get_started` names them in `toolGroupsOff`. Any tool this
skill names may be off. When a step needs a missing tool, do not work around it: ask the person to
turn its group on in Settings > Agents, then go on.
A project's planning canvases (the plan group) hold the person's notes, links and plans: `list_canvases`
lists them and `get_canvas` reads one, so read the canvas the person points at before you plan for them.
Agents never delete a person's nodes: ask with `propose_removal`, and only the person answers.
A website project's camera plan (`get_camera_plan`) is tried there until the person presses Apply
in the app: agents may propose a tour, never apply one.

## Hard rules

- Every send to Tripo or Meshy over the API (`provider` `tripo` or `meshy`) spends credits and
  waits for the person to Approve in the app. Never start one unless they asked for an API send.
  The default of this skill is `provider: "by-hand"`, which spends nothing. After an API send
  answers `waiting for approval`, poll `get_provider_job` at `pollEverySeconds`; never send
  again. Once `stopPolling` is true, tell the person where to approve and stop; nothing is lost.
- A by hand send answers `waiting for model` and lists `next`; a second by hand send of the same
  asset is refused while one waits (`by-hand-already-waiting`).
- With the Tripo Studio MCP connected, `provider: "tripo-studio"` makes the model on the person's
  Tripo Studio subscription without their hands: it waits for approval, then for you. Run those
  sends with `maquette-tripo-studio-round`, not this skill.
- `cancel_provider_jobs` withdraws your own send while it waits for approval (cancelled, not
  denied). No tool approves anything. `retry_provider_jobs` sends a failed or cancelled send
  again; ask the person first when they denied it. Once answered, `get_provider_job` carries
  `decision`: who answered, when, from which card and with what input.
- Never attach, accept or dismiss a download on a similarity score alone. LOOK at both pictures
  first (step 4).
- Never capture the screen. Renders are files written headless.

## 1. Choose what to send

1. `list_projects`, `list_assets` (`stage` filter optional): take assets that sit at Refs with a
   full set of views. If views are missing or refs are weak, run `maquette-lab-round` first.
2. `get_ref_views` per asset. A send carries front, left, back and right in that order.
3. `get_credits` `{ project }` shows balances and the ledger of paid sends, API spend and By hand
   subscription spend apart, each agent's send with the `decision` that approved it. It spends nothing; report it when the person asks about cost.

## 2. Write the handoffs

`send_to_3d` `{ project, asset, provider: "by-hand", service?, variant?, images?, mesh?, rig?,
overrides? }`

- `service` is whose website the settings card is for: `tripo` (default) or `meshy`.
- `variant`: `prop` or `character`, by default from the asset's kind.
- Tripo only: `mesh` is `hd-model` or `smart-mesh` (Smart Mesh P2.0); `rig` is `biped` (Mixamo
  skeleton), `quadruped`, `multi-legged` or `none`. Default is biped for a character that rigs,
  else none. Pick `none` for props and when the person will rig elsewhere; pick `multi-legged`
  for spiders and crabs, `quadruped` for four legged animals. A non-humanoid rig needs the
  person's attention afterwards: see `maquette-character-rig`.
- More than the front view goes as Multiview to 3D, each image in the slot of its view.
- `overrides` changes preset fields for this send only (an unknown name is refused with the valid
  list), for example `{ "faceLimit": 20000 }`.

For several assets use `send_batch_to_3d` `{ project, provider: "by-hand", service?, items: [{
asset, variant?, images?, overrides?, mesh?, rig? }], mesh?, rig?, overrides? }` (24 at most;
per item values win over the batch).

When the person asked for a Meshy API send (`provider: "meshy"`), always pass
`overrides: { "shouldRemesh": true, "targetPolycount": <budget> }` (15000 to 20000 suits most
props) and a short texture `prompt`. Without remesh Meshy returns its raw mesh, often over 500k
triangles, and decimating that in Blender crumples hard surface props. A batch takes one approval.

Read the answer:

- `refWarnings`: small, cropped, busy background, one view only, a view that differs from the
  front. They never stop a send. Tell the person which assets carry them; offer to fix first.
- `modelWarning`: the asset already has a model (for example from the library). The send makes
  its NEXT version and the library entry is unchanged.
- The handoff folder and `exportName`, the name the site's file must carry:
  `maq_<project>_<asset>_v<n>_<provider>` (for example `maq_moon-island_stone-well_v1_tripo.glb`).
  A download with that name lands in the inbox on its own. `n` is the asset's send number in its
  project, so two projects can each wait for a `v1` of the same asset: always give the person the
  whole name from the answer, never one you built yourself.
- `id` and `project`: job ids are numbered per project (`stone-well-1` can be a send of two
  projects). Keep both, and pass `project` with the id to `get_provider_job` and
  `cancel_provider_jobs`.

Give the person a checklist per asset: open the folder, upload the images in the slots the card
names, apply the settings on the card (mesh, rig, face limit), generate, export GLB with the
expected name, save it where the Downloads watcher looks (Settings > 3D providers).

## 3. Read what is waiting

`list_handoffs` `{ project? }` reads only:

- `pending`: each By hand send waiting (job and project, asset, provider, export name, folder,
  front ref). A send from before the project was part of the name waits for
  `maq_<asset>_v<n>_<provider>`.
- `watcher`: null when no watcher runs. Then nothing arrives on its own; tell the person to turn
  it on or use `add_model_file` (step 5).
- `needsLook`: downloads whose picture looks like a waiting send's, whose name is close, or that
  came for the only send waiting. Each names the asset it looks like and why.
- `unmatched`: files it could not place.
- `arrivals`: every recent file and its state.
- Each `needsLook` or `unmatched` entry has `suggestions`, every waiting send ranked best first
  with `score` (0 to 1), `picture` (how alike the headless front render and the send's front ref
  are; null until the render is in or without Blender), `name`, and `image` (the ref compared);
  `render` is the download's front render PNG.

Exact `maq_...` names need nothing from you: they are in the inbox (`list_inbox`). While Blender is
missing the app holds new downloads and matches them by picture when it is back; say so if
`list_handoffs` shows files waiting and the person says Blender is not installed.

## 4. Match by picture, then look

Sites often name downloads after the caption ("stone well 3d model.glb"). For each file in
`needsLook` or `unmatched`:

1. Collect the pictures: the download's front render (`render` in its top suggestion, or make
   one: `render_thumbnail` `{ file }` for a model inside the workspace, which returns a PNG path;
   for a file outside it run
   `blender -b --factory-startup -P <skill>/scripts/render_front.py -- download.glb out front`),
   and the front ref of EVERY waiting send (`image` in the suggestions, or `refs/...` of the
   asset).
2. Build a contact sheet so the candidates sit side by side, with ffmpeg:
   `ffmpeg -y -i render.png -i ref_a.png -i ref_b.png -filter_complex
"[0]scale=-2:384[a];[1]scale=-2:384[b];[2]scale=-2:384[c];[a][b][c]hstack=inputs=3" sheet.png`
   First tile the download, then each candidate ref. Write sheets outside the workspace and the
   repo (a scratch folder).
3. LOOK at the sheet (read the PNG). Compare silhouette, proportions, colour, held items, and any
   feature that is unique to one asset. Say what matches and what does not.
4. Decide:
   - One clear match you can name a reason for: `attach_download` `{ arrival, project, asset }`
     (`arrival` is the download's `id` from `list_handoffs`). It answers with `inboxFile` and the
     `job` it went to.
   - Two assets look alike (two variants of one thing): ask the person. Do not guess.
   - Not a Maquette model or not one of these: `dismiss_download` `{ arrival }`, only after the
     person agrees; it never asks about that file again.
5. A download that never reached Downloads, or a file you or the person fixed elsewhere:
   `add_model_file` `{ project, asset, path, accept? }` with an absolute path to a `.glb`,
   `.gltf`, `.fbx` or `.obj`. A file already inside the inbox or a project's `models` folder is
   refused. It is copied, never moved. With `accept: true` it is accepted at once.

## 5. Check, then accept

1. `list_inbox`: kind, size, triangles, worst check, `aimedAt` for an attached file.
2. `get_inbox_checks` `{ id }`. What the common findings mean:
   - Textures at 4096 px: normal for a provider export. They shrink at export to the compression
     preset, so this is information, not a defect.
   - No PBR maps (no metal or roughness, no normal): normal for some provider modes. It only
     matters if the person wanted PBR; say so, do not redo for it.
   - Triangles over budget: a Decimate fix-up is offered; a rigged model never gets Decimate (it
     would tear the weights), the person reduces it in Blender or redoes with a lower face limit.
   - Merged objects, "One mesh, no parts" on a prop: a Split into parts fix-up can follow; not an
     error for a single object.
   - Rig is not Mixamo (characters), hair or tail weighted to finger bones, no clips: hand off to
     `maquette-character-rig` before accepting as final.
   - Origin away from the bottom centre, scale off: fix-ups (`add_fixups`, `set_real_size`) cover
     them.
     `list_inbox` also gives each model's `nextVersion` (what Accept would make), `replacedBy` (a
     later redo of the same send) and the `discarded` models. A model that shows replaced is the
     losing one of a redo; the person picks.
3. Accept: `accept_inbox_model` `{ id, project, asset?, name? }`. Without `asset` it goes to the
   asset the model was sent for, or the one the download was attached to. It makes a new asset
   version and closes that asset's waiting By hand send. A Tripo or Meshy API send of the asset
   keeps running. Use `name` only when a NEW asset should be made.
   For many models that all pass, `accept_inbox_models` `{ ids, project? }` (1 to 200) accepts each
   into its own asset's project and answers per model. Read the checks of each first; accepting in
   bulk is for models the person already looked at, not a way to skip the checks. The app's Inbox
   has a Table layout for the same job, and the person can open any model in a 3D quick view.
4. A character with a rig problem: accept the original as v1 first, then continue in
   `maquette-character-rig` so v1 stays as a safe base.

## 6. Library

`add_to_library` `{ project, asset, name?, tags? }` copies the newest model, picture, refs, real
size, fix-ups and tweaks into the library when the asset should be reusable. The same model again
adds nothing; a newer model of an asset already there adds the next version. A DIFFERENT design
of an existing entry (another well, same name) gets its own entry: give it its own `name`, do
not stack it as a version. For many assets at once, `add_many_to_library` `{ project, assets: [{ asset, name?, tags? }], tags? }`
(200 at most) answers per asset and goes on after a failure. `list_library` `{ query?, tag? }` first, to see what exists.

## 7. A bad generation

`redo_inbox_model` `{ id, provider?, images?, overrides?, mesh?, rig? }` (`id` is an inbox model that came from a send, `sentFor` in `list_inbox`; `redo_inbox_models` takes `ids` of one project, 24 at most) sends the
asset again prefilled from its send. For By hand it writes a new handoff and spends nothing; for
Tripo or Meshy it costs credits and waits for approval. The earlier model stays in the inbox so
the person can compare. Before redoing, say what you would change (a cleaner front ref, an
added view, another `mesh` or `rig`, a lower face limit) so the redo is not the same send again.
`discard_inbox_model` `{ id }` throws the losing model away: it moves into `inbox/.discarded/`
(never deleted, pruned after 30 days) and the send behind it closes as cancelled. Discard only
after the person picked. `restore_inbox_model` `{ name }` puts a discarded model back, aimed at the
asset it was going to; its `name` is the file name `list_inbox` lists under `discarded`.

Two versions of one asset (a Tripo against a Meshy, or before and after a fix) can be compared
part by part with `compare_versions` `{ project, asset, left: { version }, right: { version } }`,
read only. Use it to back a recommendation; the person still chooses which to keep.

## 8. Pictures of the result

`render_styles` `{ project, assets?, styles? }` makes blueprint, toon, clay, shaded, turntable or
contact sheet pictures of accepted models in headless Blender, into `exports/renders/<asset>/`. No
credits, no approval. It answers at once with a render `id`: poll `get_render`, and read the files
it names. `dryRun: true` lists what it would write. Use it to show the person a result, never as a
check of the model.

## Stop conditions

- Stop at any `waiting for approval` and report; the person answers in the app.
- Stop when a match is not clear from the pictures. Ask with the sheet's path.
- Finish by listing: what was sent, what landed (asset, version, inbox warnings), what still
  waits (`list_handoffs`), and anything that needs `maquette-character-rig`.
