/**
 * Tripo Studio (agent), for scripts/visual-check.mjs (ONLY=studio): the
 * Send to 3D form for one asset (a prop, a Smart Mesh P1 pick with its
 * rules, a character with a rig), the batch send panel with a row of its
 * own, the Board with a send in every state, the Sends sheet (waiting,
 * running at each phase, failed with the agent's reason, cancelled), the
 * Credits sheet's subscription lines, Settings > 3D providers with the
 * Studio note, and the tooltips on the new controls. The fixture is
 * ?studio=states, an agent that never moves on its own.
 */

const FIXTURE = '&scenario=configured&agents=active&studio=states';

async function chooseStudio(sheet) {
  await sheet
    .getByRole('group', { name: 'Provider' })
    .getByRole('button', { name: 'Tripo Studio (agent)' })
    .click();
}

/** The single send form: a prop, the P1 rules, then a character with a rig. */
async function formShots({ open, shot, hoverTip }) {
  const board = await open(FIXTURE, '#/board');
  await board.getByRole('button', { name: 'More for Guardian statues' }).click();
  await board.getByRole('menuitem', { name: 'Send to 3D' }).click();
  const sheet = board.getByRole('dialog', { name: /Send Guardian statues to 3D/ });
  await sheet.waitFor();
  await chooseStudio(sheet);
  await sheet.getByRole('combobox', { name: 'Studio model' }).waitFor();
  await sheet.getByRole('combobox', { name: 'Studio model' }).scrollIntoViewIfNeeded();
  await board.mouse.move(0, 0);
  await shot(board, 'studio-form-prop');

  await sheet
    .getByRole('combobox', { name: 'Studio model' })
    .selectOption({ label: 'Smart Mesh P1' });
  await sheet.getByText('500 to 20,000 triangles, or Auto').scrollIntoViewIfNeeded();
  await board.mouse.move(0, 0);
  await shot(board, 'studio-form-p1');

  await sheet
    .getByRole('combobox', { name: 'Studio model' })
    .selectOption({ label: 'Smart Mesh P2' });
  await sheet.getByRole('switch', { name: 'Symmetry' }).locator('xpath=..').click();
  await sheet.getByRole('switch', { name: 'Texture' }).locator('xpath=..').click();
  await sheet.getByText('No texture, a plain mesh.').scrollIntoViewIfNeeded();
  await board.mouse.move(0, 0);
  await shot(board, 'studio-form-p2-no-texture');

  await hoverTip(
    board,
    sheet.getByRole('switch', { name: 'Symmetry' }).locator('xpath=..'),
    'studio-form-tip-symmetry'
  );
  await hoverTip(
    board,
    sheet.getByRole('button', { name: 'Send to Tripo Studio' }),
    'studio-form-tip-send'
  );
  await board.context().close();

  const character = await open(FIXTURE, '#/board');
  await character.getByRole('button', { name: 'More for Elsheria' }).click();
  await character.getByRole('menuitem', { name: 'Send to 3D' }).click();
  const sheet2 = character.getByRole('dialog', { name: /Send Elsheria to 3D/ });
  await sheet2.waitFor();
  await chooseStudio(sheet2);
  await sheet2.getByRole('switch', { name: 'Rig' }).scrollIntoViewIfNeeded();
  await character.mouse.move(0, 0);
  await shot(character, 'studio-form-character');
  await character.context().close();
}

/** The batch panel: Studio chosen, then one asset with settings of its own. */
async function batchShots({ open, shot }) {
  const board = await open(FIXTURE, '#/board');
  await board.getByRole('checkbox', { name: 'Select Guardian statues' }).click();
  await board.getByRole('checkbox', { name: 'Select Veil gate' }).click();
  await board.getByRole('checkbox', { name: 'Select Elsheria' }).click();
  await board
    .getByRole('toolbar', { name: 'Selected assets' })
    .getByRole('button', { name: 'Send to 3D' })
    .click();
  const batch = board.getByRole('dialog', { name: /^Send \d+ assets to 3D$/ });
  await batch.waitFor();
  await chooseStudio(batch);
  await board.waitForTimeout(300);
  await shot(board, 'studio-batch');
  await batch.getByRole('button', { name: 'Custom settings for Veil gate' }).click();
  const own = batch.getByRole('group', { name: 'Veil gate settings' });
  await own
    .getByRole('combobox', { name: 'Studio model for Veil gate' })
    .selectOption({ label: 'Smart Mesh P1' });
  await board.waitForTimeout(300);
  await shot(board, 'studio-batch-custom');
  await batch.getByRole('button', { name: /^Send \d+ to Tripo Studio$/ }).click();
  await batch.getByRole('alert').waitFor();
  await shot(board, 'studio-batch-confirm');
  await board.context().close();
}

/** The Board cards and the Sends sheet with a send in every state. */
async function stateShots({ open, shot, hoverTip }) {
  const board = await open(FIXTURE, '#/board');
  await board.getByRole('button', { name: /^Sends\s*\d+/ }).waitFor();
  await shot(board, 'studio-board');
  await board.getByRole('button', { name: /^Sends\s*\d+/ }).click();
  const sends = board.getByRole('region', { name: 'Sends' });
  await sends.waitFor();
  await sends.getByText('Waiting for an agent').first().waitFor();
  await board.mouse.move(0, 0);
  await shot(board, 'studio-sends');
  const list = sends.getByRole('list').first();
  await list.scrollIntoViewIfNeeded();
  await shot(sends, 'studio-sends-list');
  await sends.getByText('Observatory arch').scrollIntoViewIfNeeded();
  await shot(sends, 'studio-sends-ended');
  await sends.getByText('Frozen angel').scrollIntoViewIfNeeded();
  await shot(sends, 'studio-sends-rig-animate');
  await hoverTip(
    board,
    sends.getByRole('button', { name: 'Stop' }).first(),
    'studio-sends-tip-stop'
  );
  await hoverTip(
    board,
    sends.getByRole('button', { name: 'Cancel' }).first(),
    'studio-sends-tip-cancel'
  );
  await board.context().close();
}

/** With the MCP server off the hint says no agent can pick a send up. */
async function offShots({ open, shot }) {
  const board = await open('&scenario=configured&studio=states', '#/board');
  await board.getByRole('button', { name: /^Sends\s*\d+/ }).click();
  await board
    .getByRole('region', { name: 'Sends' })
    .getByText(/MCP server is off/)
    .waitFor();
  await shot(board, 'studio-sends-agent-off');
  await board.context().close();
}

/** Credits: Studio sends as subscription lines. Settings: the read-only note. */
async function creditsAndSettingsShots({ open, shot }) {
  const board = await open(FIXTURE, '#/board');
  await board.getByRole('button', { name: 'More board actions' }).click();
  await board.getByRole('menuitem', { name: /^All sends/ }).click();
  await board
    .getByRole('region', { name: 'Sends' })
    .getByRole('button', { name: 'Credits' })
    .click();
  const credits = board.getByRole('dialog', { name: 'Credits' });
  await credits
    .getByRole('group', { name: 'Paid with' })
    .getByRole('button', { name: 'Subscription' })
    .click();
  await credits
    .getByText(/Tripo Studio/)
    .first()
    .waitFor();
  await shot(board, 'studio-credits-subscription');
  await board.context().close();

  const settings = await open(FIXTURE, '#/settings');
  const note = settings.getByRole('region', { name: 'Tripo Studio (agent)' });
  await note.waitFor();
  await note.scrollIntoViewIfNeeded();
  await shot(settings, 'studio-settings-note');
  await shot(note, 'studio-settings-note-card');
  await settings.context().close();
}

export async function studioShots({ open, shot, hoverTip }) {
  await formShots({ open, shot, hoverTip });
  await batchShots({ open, shot });
  await stateShots({ open, shot, hoverTip });
  await offShots({ open, shot });
  await creditsAndSettingsShots({ open, shot });
}
