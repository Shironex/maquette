---
name: maquette-tripo-studio-round
description: Run Maquette's Tripo Studio sends with the Tripo Studio MCP, from claim to a model in the Maquette inbox. Use when asked to run, work through or recover Tripo Studio sends, when get_provider_job or list_studio_jobs shows a send waiting-for-agent, or when the person wants models made on their Tripo Studio subscription instead of API credits. Needs both the Maquette and the Tripo Studio MCP connected. Not for By hand sends on the Tripo site (maquette-by-hand-round).
---

# Maquette Tripo Studio round

A Tripo Studio send is made on the person's Tripo Studio subscription. Maquette cannot call Tripo
Studio itself, so you do: Maquette keeps the queue, the settings, the credits ledger and the inbox,
and hands you the exact Studio calls with their idempotency keys. Maquette tools are its MCP tools
(`/docs/agents/mcp-tools/`); Studio tools start with `tripo_`.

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

- Only a person approves the credits. `send_to_3d` with `provider: "tripo-studio"` answers
  `waiting for approval`; poll `get_provider_job` and never send again. Once approved the send is
  `waiting-for-agent` and you may claim it.
- One idempotency key per step, exactly as the plan gives it. Reusing a key returns the first task
  and never pays twice; a new key is a new paid task. Never invent or change a key.
- On an unknown outcome (a timeout, a dropped connection, a restart) recover the task by key with
  `tripo_get_model_task_by_idempotency_key` and `action: "recover_task"`. Stop on `found: false`
  or `admission_unconfirmed: true` and tell the person; never submit blindly.
- Never print, log or repeat signed URLs, upload grants or object keys, in chat, files or commits.
  Keep them in shell variables; say "uploaded" and "downloaded", not the URL.
- Run a few sends at a time (two or three), within the plan's concurrency, not the whole queue.
- Any failure you cannot fix ends with `fail_studio_job` and a plain reason. Never leave a claim
  hanging: a claim that is quiet for 10 minutes may be taken over by another agent.
- State credit figures as reference estimates; the ledger settles on the figures you report.

## 1. Find the work

1. `list_studio_jobs` `{ project? }` reads only. Each send has `id`, `project`, `assetName`,
   `studioSettings` (model, quad, symmetry, faceLimit, texture, textureQuality, pbr, delight, rig),
   `estimate`, `agent` (who holds it, the tasks already reported) and `claimable`.
2. Take a `claimable` send. Several waiting: oldest first, a few at a time.

## 2. Claim it

`claim_studio_job` `{ project, id, takeover? }` answers:

- `claim`: pass it to every `report_studio_task`, `deliver_studio_model` and `fail_studio_job`.
- `plan.views`: each ref image to upload, its absolute `path`, `contentType` and `arg` (the model
  call argument its upload goes in: `image_key` for one image, `front`, `left`, `back` or `right`
  for multiview).
- `plan.model`: the Studio `tool` (`tripo_image_to_model` or `tripo_multiview_to_model`), its
  `args` (the idempotency key among them) and `fill`, the arguments you add yourself.
- `plan.rig` (or null) and `plan.retarget` (one entry per clip, with `motion`, `lookup` when set,
  and `clipFrom`: where that clip's own file comes from for the delivery).
- `agent.steps`: tasks already reported, after a restart or a takeover. Do not start those again:
  recover them by key and continue from the next step.

`studio-job-held` means another agent holds it and was heard from lately. Leave it. Use
`takeover: true` only when you know that agent stopped.

## 3. Upload the refs

For each entry of `plan.views`:

1. `tripo_create_image_upload_grant` `{ content_type, size_bytes }` with the file's real size.
2. PUT the bytes to the grant's URL with exactly the headers the grant lists, nothing added:
   `curl --http2 -fsS -X PUT -H "<each header>" --data-binary @<path> "$UPLOAD_URL"`.
3. Only after the PUT succeeded, put the grant's `object_key` in the model call under the view's
   `arg`.

## 4. Make the model

1. Call `plan.model.tool` with `plan.model.args` plus the `fill` arguments. Change nothing else.
2. `report_studio_task` `{ project, id, claim, step: "model", taskId, status: "running" }` at once.
3. Poll `tripo_get_model_task` (every 10 to 20 seconds); report each change with `progress` 0 to 1.
4. On success report `status: "success"` with `modelId` (the task's `result_model_id`) and
   `credits` when Studio states them. On failure report `status: "failed"`, then step 7.

Every report answers `cancelled`. When it is true the person cancelled the send in Maquette:
call `tripo_cancel_model_task` for each id in `cancelTasks`, then stop. Do not deliver. A task
you made after the cancel still gets one last `report_studio_task` with your claim, so its cost
reaches the ledger; only the agent that held the send can report after a cancel.

## 5. Rig and clips (characters)

Only when `plan.rig` is not null, after the model succeeded:

1. Call `tripo_rig_model` with `plan.rig.args` and `source_model_id` set to the model's id. Report
   it as `step: "rig"`, poll, report success with the rigged `modelId`.
2. For each `plan.retarget` entry: when it has `lookup`, find the motion with
   `tripo_list_motion_presets` `{ topology }` and pick the preset whose title matches
   `lookup.name`; put its id in `motion_id`. Call `tripo_retarget_model` with the entry's
   `call.args`, `source_model_id` set to the rigged model's id. Report `step: "retarget"` with the
   entry's `motion`.
3. Poll each retarget to success and report it with its `modelId`. Studio keeps every clip as
   its own skeleton only GLB (one skin, one animation, no mesh): note the task's
   `retarget_result.download_url` (`tripo_get_model_task`), or find the clip later in
   `tripo_get_model_asset`'s `animations` on the rigged model. Keep the URL in a shell variable.
4. A clip that fails or has no matching preset: report it failed and go on; the delivery names
   the missing clips. A failed rig fails the send (step 7).

## 6. Deliver

1. `tripo_get_model_asset` on the model id (the rigged one for a character); it gives
   `model_url`, the owned GLB, without spending export quota. For a character that file has the
   mesh and the skin but no animation: the clips come separately (next step).
2. Download it to a scratch folder outside the workspace and the repo (Maquette refuses a link or
   a file inside the workspace's own folders): `curl --http2 -fsS -o <scratch>/<id>.glb "$MODEL_URL"`.
3. Characters: download each successful retarget's clip the same way, one `.glb` per motion, from
   its `retarget_result.download_url` or its `animations` entry in `tripo_get_model_asset`
   (`curl --http2 -fsS -o <scratch>/<id>-walk.glb "$CLIP_URL"`). Do not use `tripo_export_model`
   to bake them in: it may spend export quota, and Maquette adds the clips itself for free.
4. `deliver_studio_model` `{ project, id, claim, path, clips?, credits? }` with absolute paths;
   `clips` is `[{ path, motion }]`, `motion` as the retarget entry names it (`preset:walk`) or its
   short name (`walk`). Maquette checks every file is a GLB, unpacks meshopt compression, adds the
   clips to the model by bone name, copies it into the inbox as the asset's next version and ends
   your claim. A clip of a motion the send does not list, or a path it cannot read, refuses the
   whole delivery: fix it and deliver again. `credits` is the whole send's cost when Studio said so.
5. The answer has `inboxFile` and `clips`: every clip the send asked for with `status` `added`,
   `in-model`, `refused` (with `reason`, such as bones that do not match), `not-delivered`
   (retargeted, but you passed no file) or `not-retargeted`. Report any that are not `added` or
   `in-model` to the person. `get_inbox_checks` `{ id }` reads its checks; the clips row names
   asked for clips the model came without. Accepting is the person's call unless they asked you
   to (`maquette-by-hand-round`, step 5, explains the checks). A rigged character with a rig
   problem goes to `maquette-character-rig`.

## 7. Fail or recover

- A call that errors or times out: recover by key first (hard rules). Found and running: report it
  and keep polling. Found and failed: report it failed.
- Nothing left to try: `fail_studio_job` `{ project, id, claim, reason, credits? }`. The reason is
  one sentence a person can act on, never a URL or grant (links and signed queries are removed).
  Report every task you submitted with `report_studio_task` first: the ledger keeps only what
  finished, reported tasks cost. A person or `retry_provider_jobs` may send it again later; that waits for approval again.

## Stop conditions

- Stop at `waiting for approval` and report; the person answers in the app.
- Stop when the Tripo Studio MCP is not connected or refuses to sign in: tell the person, and claim
  nothing.
- Finish by listing per send: the asset, what landed (inbox file, unpacked, clips, warnings), what
  failed and why, and anything still waiting (`list_studio_jobs`).
