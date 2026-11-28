/**
 * Send to 3D: the open project's provider jobs (kept fresh by
 * `providerUpdate`), the Send to 3D panel and the API key status.
 */
import { create } from 'zustand';
import { commands, errorMessage } from '@/ipc/client';
import {
  PROVIDER_LABEL,
  SERVICE_LABEL,
  STUDIO_WAIT_NOTE,
  jobKey,
  sameJob,
  settingsService,
} from './providers';
import { initialMatches } from './batch';
import { createBatchSlice } from './create-batch-slice';
import { createRedoSlice } from './create-redo-slice';
import { draftFrom, foldIn, notify, sendRequest, upsert } from './providers-store-helpers';
import type { ProvidersStore } from './providers-store.types';

/** Only the newest key read may answer: a slow older one must not replace it. */
let newestKeysRead = 0;

export const useProvidersStore = create<ProvidersStore>((set, get, api) => ({
  ...createBatchSlice(set, get, api),
  ...createRedoSlice(set, get, api),
  project: null,
  jobs: [],
  jobsReadFor: null,
  keys: [],
  keysReading: false,
  panel: null,
  queueOpen: false,
  sending: false,
  busy: [],
  keyBusy: null,
  checklistOpen: false,
  downloads: null,

  load: async project => {
    if (get().project !== project) {
      // The Send to 3D sheets belong to the project they opened in.
      const { panel, batch, downloads } = get();
      set({
        project,
        jobs: [],
        jobsReadFor: null,
        panel: panel && panel.project !== project ? null : panel,
        batch: batch && batch.project !== project ? null : batch,
        downloads: downloads && downloads.project !== project ? null : downloads,
      });
    }
    try {
      const jobs = await commands.providerJobs(project);
      if (get().project === project) set({ jobs, jobsReadFor: project });
    } catch (error) {
      notify('failed', 'Could not read Sends', errorMessage(error));
    }
  },

  onEvent: event => {
    if (event.type !== 'job') return;
    const job = event.job;
    if (job.project !== get().project) return;
    const before = get().jobs.find(j => sameJob(j, job));
    set(s => ({
      jobs: upsert(s.jobs, job),
      panel:
        s.panel?.handoff && sameJob(s.panel.handoff, job) ? { ...s.panel, handoff: job } : s.panel,
    }));
    if (!before || before.state === job.state) return;
    const name = `${job.assetName}`;
    if (job.state === 'inbox') {
      notify(
        'done',
        `${name} is in the Inbox`,
        `${PROVIDER_LABEL[job.provider]} finished. Check the model and accept it.`
      );
    } else if (job.state === 'failed') {
      notify(
        'failed',
        `${PROVIDER_LABEL[job.provider]} could not make ${name}`,
        job.message ?? undefined
      );
    }
  },

  openPanel: async (project, asset) => {
    const opened = {
      project,
      asset,
      options: null,
      draft: null,
      initial: null,
      handoff: null,
      error: null,
    };
    set({ panel: opened });
    try {
      const options = await commands.providerSendOptions(project, asset);
      // By identity: a Redo of the same asset opened meanwhile keeps its own draft.
      if (get().panel !== opened) return;
      const draft = draftFrom(options);
      set({ keys: options.keys, panel: { ...opened, options, draft, initial: draft } });
    } catch (error) {
      if (get().panel === opened) set({ panel: { ...opened, error: errorMessage(error) } });
    }
  },

  closePanel: () => set({ panel: null }),

  setDraft: patch => {
    const panel = get().panel;
    if (!panel?.draft) return;
    let draft = { ...panel.draft, ...patch };
    // A new variant starts from that variant's saved preset.
    if (patch.variant && patch.variant !== panel.draft.variant && panel.options) {
      const fresh = draftFrom({ ...panel.options, variant: patch.variant }, draft.provider);
      draft = {
        ...draft,
        tripo: fresh.tripo,
        meshy: fresh.meshy,
        studio: fresh.studio,
        tripoStudio: fresh.tripoStudio,
      };
    }
    if (patch.provider && patch.provider !== 'by-hand')
      draft.service = settingsService(patch.provider);
    set({ panel: { ...panel, draft } });
  },

  resetDraft: () => {
    const panel = get().panel;
    if (!panel?.draft || !panel.options) return;
    const fresh = draftFrom(
      { ...panel.options, variant: panel.draft.variant },
      panel.draft.provider
    );
    set({
      panel: {
        ...panel,
        draft: {
          ...panel.draft,
          tripo: fresh.tripo,
          meshy: fresh.meshy,
          studio: fresh.studio,
          tripoStudio: fresh.tripoStudio,
        },
      },
    });
  },

  send: async () => {
    const panel = get().panel;
    const draft = panel?.draft;
    if (!panel || !draft || get().sending) return;
    set({ sending: true });
    try {
      const job = await commands.providerSend(sendRequest(panel, draft));
      set(s => ({ jobs: foldIn(s, job) }));
      if (job.provider === 'by-hand') {
        set(s => ({ panel: s.panel ? { ...s.panel, handoff: job } : null }));
      } else {
        set({ panel: null });
        notify(
          'done',
          job.provider === 'tripo-studio'
            ? `${job.assetName} is waiting for an agent`
            : `${job.assetName} is on its way to ${PROVIDER_LABEL[job.provider]}`,
          job.redoOf
            ? 'Follow it in Sends. The earlier model stays in the Inbox, so you can compare both and accept one.'
            : job.provider === 'tripo-studio'
              ? STUDIO_WAIT_NOTE
              : 'Follow it in Sends. The model lands in the Inbox when it is done.'
        );
      }
    } catch (error) {
      notify('failed', 'Could not send', errorMessage(error));
    } finally {
      set({ sending: false });
    }
  },

  showHandoff: job =>
    set({
      panel: {
        project: job.project,
        asset: job.asset,
        options: null,
        draft: null,
        initial: null,
        handoff: job,
        error: null,
      },
    }),

  setQueueOpen: queueOpen =>
    set(s => ({ queueOpen, checklistOpen: queueOpen ? false : s.checklistOpen })),

  cancel: async ref => {
    const key = jobKey(ref);
    set(s => ({ busy: [...s.busy, key] }));
    try {
      const job = await commands.providerCancel(ref.project, ref.id);
      set(s => ({ jobs: foldIn(s, job) }));
      notify('info', `${job.assetName} cancelled`, job.message ?? undefined);
    } catch (error) {
      notify('failed', 'Could not cancel', errorMessage(error));
    } finally {
      set(s => ({ busy: s.busy.filter(b => b !== key) }));
    }
  },

  handBack: async (ref, file) => {
    const key = jobKey(ref);
    set(s => ({ busy: [...s.busy, key] }));
    try {
      const job = await commands.providerHandBack(ref.project, ref.id, file);
      set(s => ({
        jobs: foldIn(s, job),
        panel: s.panel?.handoff && sameJob(s.panel.handoff, ref) ? null : s.panel,
      }));
      notify(
        'done',
        `${job.assetName} is in the Inbox`,
        'The checks are running. Accept it there.'
      );
    } catch (error) {
      notify('failed', 'Could not take the model', errorMessage(error));
    } finally {
      set(s => ({ busy: s.busy.filter(b => b !== key) }));
    }
  },

  openHandoff: async ref => {
    try {
      await commands.providerOpenHandoff(ref.project, ref.id);
    } catch (error) {
      notify('failed', 'Could not open the folder', errorMessage(error));
    }
  },

  clearFinished: async () => {
    const project = get().project;
    if (!project) return;
    try {
      const jobs = await commands.providerClearFinished(project);
      if (get().project === project) set({ jobs });
    } catch (error) {
      notify('failed', 'Could not clear the queue', errorMessage(error));
    }
  },

  loadKeys: async () => {
    const read = ++newestKeysRead;
    set({ keysReading: true });
    try {
      const keys = await commands.providerKeys();
      if (read === newestKeysRead) set({ keys });
    } catch (error) {
      notify('failed', 'Could not read the keychain', errorMessage(error));
    } finally {
      if (read === newestKeysRead) set({ keysReading: false });
    }
  },

  saveKey: async (service, key) => {
    set({ keyBusy: service });
    try {
      const status = await commands.providerKeySave(service, key);
      set(s => ({ keys: [...s.keys.filter(k => k.service !== service), status] }));
      notify(
        'done',
        `${SERVICE_LABEL[service]} key saved`,
        'It is in the keychain, not in any file.'
      );
      return true;
    } catch (error) {
      notify('failed', `Could not save the ${SERVICE_LABEL[service]} key`, errorMessage(error));
      return false;
    } finally {
      set({ keyBusy: null });
    }
  },

  removeKey: async service => {
    set({ keyBusy: service });
    try {
      const status = await commands.providerKeyRemove(service);
      set(s => ({ keys: [...s.keys.filter(k => k.service !== service), status] }));
      notify('info', `${SERVICE_LABEL[service]} key removed`, 'It is gone from the keychain.');
    } catch (error) {
      notify('failed', `Could not remove the ${SERVICE_LABEL[service]} key`, errorMessage(error));
    } finally {
      set({ keyBusy: null });
    }
  },

  testKey: async (service, key) => {
    set({ keyBusy: service });
    try {
      return await commands.providerKeyTest(service, key);
    } catch (error) {
      return { service, ok: false, balance: null, message: errorMessage(error) };
    } finally {
      set({ keyBusy: null });
    }
  },

  setChecklistOpen: checklistOpen =>
    set(s => ({ checklistOpen, queueOpen: checklistOpen ? false : s.queueOpen })),

  checkDownloads: async () => {
    const project = get().project;
    if (!project) return;
    set({ downloads: { project, scan: null, error: null, choices: {}, used: [] } });
    try {
      const scan = await commands.providerCheckDownloads(project);
      if (get().downloads?.project !== project) return;
      set({ downloads: { project, scan, error: null, choices: initialMatches(scan), used: [] } });
    } catch (error) {
      if (get().downloads?.project !== project) return;
      set({
        downloads: { project, scan: null, error: errorMessage(error), choices: {}, used: [] },
      });
    }
  },

  chooseMatch: (path, job) => {
    const downloads = get().downloads;
    if (!downloads) return;
    set({ downloads: { ...downloads, choices: { ...downloads.choices, [path]: job } } });
  },

  useDownload: async path => {
    const scanned = get().downloads;
    const id = scanned?.choices[path];
    if (!scanned || !id) return;
    // The scan lists one project's sends, so its ids are that project's.
    const job = { project: scanned.project, id };
    await get().handBack(job, path);
    // A failed hand-back keeps the job waiting; only a taken file is done.
    if (get().jobs.find(j => sameJob(j, job))?.state === 'waiting') return;
    const downloads = get().downloads;
    if (downloads) set({ downloads: { ...downloads, used: [...downloads.used, path] } });
  },

  closeDownloads: () => set({ downloads: null }),

  addModel: async job => {
    try {
      const file = await commands.dialogPickModel('Choose the model you made');
      if (file) await get().handBack(job, file);
    } catch (error) {
      notify('failed', 'Could not open the file picker', errorMessage(error));
    }
  },

  addModelFile: async (project, asset) => {
    try {
      const file = await commands.dialogPickModelFile('Choose the model file to add');
      if (!file) return;
      const added = await commands.inboxAddModelFile(project, asset, file);
      notify(
        'done',
        `${added.assetName} is in the Inbox`,
        'The checks are running. Accept it there to make the next version.'
      );
      if (added.job) await get().load(project);
    } catch (error) {
      notify('failed', 'Could not add the model file', errorMessage(error));
    }
  },

  openSite: async service => {
    try {
      await commands.providerOpenSite(service);
    } catch (error) {
      notify('failed', `Could not open ${SERVICE_LABEL[service]}`, errorMessage(error));
    }
  },

  revealImage: async (job, image) => {
    try {
      await commands.providerRevealImage(job.project, job.id, image);
    } catch (error) {
      notify('failed', 'Could not show the image', errorMessage(error));
    }
  },
}));
