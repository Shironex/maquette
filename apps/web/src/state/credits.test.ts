import { describe, expect, it } from 'vitest';
import type { Spend } from '@/ipc/client';
import {
  outcomeChip,
  spendProviderLabel,
  DAY_MS,
  balanceView,
  creditTotals,
  csvName,
  estimateText,
  filterSpends,
  formatCredits,
  ledgerProjects,
  shareText,
  OUTCOME_CHIP,
  spendKey,
  spendsCsv,
} from './credits';

const NOW = 1_800_000_000_000;

const spend = (patch: Partial<Spend>): Spend => ({
  project: 'frostveil',
  job: 'veil-gate-1',
  asset: 'veil-gate',
  assetName: 'Veil gate',
  service: 'tripo',
  task: 'task-1',
  summary: 'Tripo H3.1, 1 image',
  sentAtMs: NOW - DAY_MS,
  settledAtMs: NOW - DAY_MS + 60_000,
  credits: 30,
  estimated: false,
  outcome: 'succeeded',
  redoOf: null,
  viaAgent: false,
  source: 'api',
  ...patch,
});

describe('credit numbers', () => {
  it('formats whole and part credits', () => {
    expect(formatCredits(1240)).toBe('1,240');
    expect(formatCredits(12.5)).toBe('12.5');
    expect(formatCredits(null)).toBe('0');
    expect(estimateText(30)).toBe('About 30 credits');
    expect(estimateText(1)).toBe('About 1 credit');
    expect(estimateText(null)).toBeNull();
    expect(shareText(0.184)).toBe('18%');
    expect(OUTCOME_CHIP.cancelled).toEqual({ status: 'failed', label: 'Cancelled' });
  });
});

describe('the ledger view', () => {
  const spends = [
    spend({ job: 'veil-gate-2', redoOf: 'veil-gate-1', credits: 30 }),
    spend({
      job: 'spire-1',
      service: 'meshy',
      project: 'rooftop',
      sentAtMs: NOW - 20 * DAY_MS,
      credits: 20,
    }),
    spend({ job: 'old-1', sentAtMs: NOW - 90 * DAY_MS, credits: 50, estimated: true }),
    spend({ job: 'lamp-1', outcome: 'refunded', credits: 0 }),
  ];

  it('keys a send by project, job and task, since job ids come back', () => {
    const again = spend({ task: 'task-2' });
    expect(spendKey(spend({}))).not.toBe(spendKey(again));
    expect(spendKey(spend({ project: 'rooftop' }))).not.toBe(spendKey(spend({})));
    expect(spendKey(spend({ task: null }))).toBe('api/frostveil/veil-gate-1/');
    expect(spendKey(spend({ source: 'subscription' }))).not.toBe(spendKey(spend({})));
  });

  it('filters by project, provider and source', () => {
    const api = { project: null, service: null, source: 'api' } as const;
    expect(filterSpends(spends, { ...api, project: 'rooftop' }).map(s => s.job)).toEqual([
      'spire-1',
    ]);
    expect(filterSpends(spends, { ...api, service: 'tripo' })).toHaveLength(3);
    expect(ledgerProjects(spends)).toEqual(['frostveil', 'rooftop']);
    const web = spend({ job: 'lamp-2', source: 'subscription', credits: 30 });
    const mixed = [...spends, web];
    expect(filterSpends(mixed, api)).toHaveLength(4);
    expect(filterSpends(mixed, { ...api, source: 'subscription' })).toEqual([web]);
    expect(creditTotals(filterSpends(mixed, api), NOW).total).toBe(100);
  });

  it('totals the last 7 and 30 days and the share that went on redos', () => {
    const totals = creditTotals(spends, NOW);
    expect(totals).toMatchObject({
      week: 30,
      month: 50,
      total: 100,
      sends: 4,
      redos: 1,
      estimated: 1,
    });
    expect(totals.redoShare).toBeCloseTo(0.3);
    expect(creditTotals([], NOW).redoShare).toBe(0);
  });

  it('writes CSV oldest first, quoting what needs it', () => {
    const csv = spendsCsv([
      spend({ summary: 'Meshy 6, "4K", PBR', job: 'b-1', sentAtMs: NOW }),
      spend({ job: 'a-1', sentAtMs: NOW - DAY_MS, redoOf: 'a-0', estimated: true }),
    ]);
    const [header, first, second] = csv.trimEnd().split('\n');
    expect(header).toBe(
      'sent_at,project,asset,job,provider,source,task,settings,credits,estimated,outcome,redo_of,via_agent'
    );
    expect(first).toContain(',a-1,tripo,api,task-1,');
    expect(first).toMatch(/,30,true,succeeded,a-0,false$/);
    expect(second).toContain('"Meshy 6, ""4K"", PBR"');
    expect(csvName(NOW)).toBe('maquette-credits-2027-01-15.csv');
  });

  it('keeps text a spreadsheet would run as a formula as plain text', () => {
    const names = ['=HYPERLINK("x")', '+1', '-2+3', '@SUM(A1)', '\tTab', '\rReturn'];
    const rows = spendsCsv(names.map((assetName, n) => spend({ assetName, sentAtMs: NOW + n })))
      .trimEnd()
      .split('\n')
      .slice(1);
    const asset = (row: string) => row.split(',')[2];
    expect(rows.map(asset)).toEqual([
      '"\'=HYPERLINK(""x"")"',
      "'+1",
      "'-2+3",
      "'@SUM(A1)",
      "'\tTab",
      `"'\rReturn"`,
    ]);
    // Numbers stay numbers.
    expect(spendsCsv([spend({ credits: 12.5 })])).toContain(',12.5,');
  });

  it('reads a balance, a missing key and a failed ask', () => {
    expect(balanceView({ key: true, credits: 1240, held: 30, error: null }, false)).toEqual({
      value: '1,240',
      note: '30 held by running tasks',
      tone: 'ok',
    });
    expect(balanceView({ key: true, credits: 380, held: null, error: null }, false).note).toBe(
      'credits left'
    );
    expect(balanceView({ key: false, credits: null, held: null, error: null }, false).value).toBe(
      'No key'
    );
    expect(
      balanceView({ key: true, credits: null, held: null, error: 'Tripo refused the key.' }, false)
    ).toMatchObject({ value: 'Unknown', tone: 'error' });
    expect(balanceView(undefined, true).note).toBe('Asking');
  });
});

describe('the outcome chip', () => {
  it('says a By hand send waits for a person, and an API one runs', () => {
    expect(outcomeChip({ outcome: 'pending', source: 'subscription' }).label).toBe('Waiting');
    expect(outcomeChip({ outcome: 'pending', source: 'api' }).label).toBe('Running');
    expect(outcomeChip({ outcome: 'succeeded', source: 'subscription' }).label).toBe('Succeeded');
  });

  it('says a pending Tripo Studio send is running, and names it in the row', () => {
    const studio = {
      outcome: 'pending',
      source: 'subscription',
      summary: 'Tripo Studio (agent), HD v3.1, 1 image',
    } as const;
    expect(outcomeChip(studio).label).toBe('Running');
    expect(spendProviderLabel({ ...studio, service: 'tripo' })).toBe('Tripo Studio');
    expect(
      spendProviderLabel({ ...studio, service: 'tripo', summary: 'By hand on Tripo Studio' })
    ).toBe('Tripo');
  });
});
