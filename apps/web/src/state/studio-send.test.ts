import { describe, expect, it } from 'vitest';
import type { StudioRigging, TripoStudioSettings } from '@/ipc/client';
import { defaultConfig } from '@/ipc/mock/fixtures';
import {
  STUDIO_MIN_FACES,
  normalizeStudio,
  stepLabel,
  studioBudgetFaces,
  studioDefaultsFor,
  studioFieldRules,
  studioFromPreset,
  studioMaxFaces,
  studioModelFromApi,
  studioProblem,
  studioSettingsSummary,
} from './studio-send';

const presets = defaultConfig().providers;

const hd = (patch: Partial<TripoStudioSettings> = {}): TripoStudioSettings => ({
  ...studioFromPreset(presets.tripo.prop, 'prop'),
  model: 'v3.1-20260211',
  geometryQuality: 'standard',
  quad: false,
  symmetry: false,
  faceLimit: 0,
  texture: true,
  pbr: true,
  delight: true,
  rig: null,
  ...patch,
});

describe('the Tripo Studio ranges', () => {
  it('follow the core for every model, topology and geometry level', () => {
    expect(studioMaxFaces('Nexus-v1.0-20260214', false, 'standard')).toBe(20_000);
    expect(studioMaxFaces('Nexus-v1.0-20260214', true, 'standard')).toBe(20_000);
    expect(studioMaxFaces('Nexus-v2.0-20260801', true, 'standard')).toBe(25_000);
    expect(studioMaxFaces('Nexus-v2.0-20260801', false, 'standard')).toBe(50_000);
    expect(studioMaxFaces('v3.0-20250812', true, 'standard')).toBe(50_000);
    expect(studioMaxFaces('v3.0-20250812', false, 'standard')).toBe(1_000_000);
    expect(studioMaxFaces('v3.1-20260211', false, 'standard')).toBe(1_000_000);
    expect(studioMaxFaces('v3.1-20260211', false, 'detailed')).toBe(2_000_000);
    expect(studioMaxFaces('v3.1-20260211', true, 'detailed')).toBe(50_000);
  });

  it('say which controls a model has', () => {
    expect(studioFieldRules(hd())).toMatchObject({ geometry: true, quad: true, symmetry: false });
    expect(studioFieldRules(hd({ model: 'v3.0-20250812' })).geometry).toBe(false);
    expect(studioFieldRules(hd({ model: 'Nexus-v1.0-20260214' }))).toMatchObject({
      quad: false,
      symmetry: false,
    });
    expect(studioFieldRules(hd({ model: 'Nexus-v2.0-20260801' })).symmetry).toBe(true);
  });
});

describe('normalizing Tripo Studio settings', () => {
  it('makes Smart Mesh P1 triangles only, up to 20,000 faces', () => {
    const next = normalizeStudio(
      hd({ model: 'Nexus-v1.0-20260214', quad: true, symmetry: true, faceLimit: 90_000 }),
      'prop'
    );
    expect(next).toMatchObject({ quad: false, symmetry: false, faceLimit: 20_000 });
    expect(studioProblem(next)).toBeNull();
  });

  it('keeps symmetry for Smart Mesh P2 only', () => {
    const p2 = normalizeStudio(hd({ model: 'Nexus-v2.0-20260801', symmetry: true }), 'prop');
    expect(p2.symmetry).toBe(true);
    expect(normalizeStudio({ ...p2, model: 'v3.0-20250812' }, 'prop').symmetry).toBe(false);
  });

  it('keeps detailed geometry for HD v3.1 only', () => {
    const detailed = normalizeStudio(hd({ geometryQuality: 'detailed' }), 'prop');
    expect(detailed.geometryQuality).toBe('detailed');
    expect(normalizeStudio({ ...detailed, model: 'v3.0-20250812' }, 'prop').geometryQuality).toBe(
      'standard'
    );
  });

  it('clamps a polycount into range and leaves Auto alone', () => {
    expect(normalizeStudio(hd({ faceLimit: 120 }), 'prop').faceLimit).toBe(STUDIO_MIN_FACES);
    expect(normalizeStudio(hd({ faceLimit: 5_000_000 }), 'prop').faceLimit).toBe(1_000_000);
    expect(normalizeStudio(hd({ faceLimit: 0 }), 'prop').faceLimit).toBe(0);
    // Quads lower the ceiling, so a limit that fit as triangles is pulled down.
    expect(normalizeStudio(hd({ faceLimit: 400_000, quad: true }), 'prop').faceLimit).toBe(50_000);
  });

  it('drops PBR and Remove lighting without a texture', () => {
    const next = normalizeStudio(hd({ texture: false }), 'prop');
    expect(next).toMatchObject({ texture: false, pbr: false, delight: false });
  });

  it('gives a rig to a character only', () => {
    const rig: StudioRigging = {
      topology: 'biped',
      spec: 'mixamo',
      animations: ['preset:walk'],
    };
    expect(normalizeStudio(hd({ rig }), 'prop').rig).toBeNull();
    expect(normalizeStudio(hd({ rig }), 'character').rig).toEqual(rig);
  });
});

describe('the Tripo Studio refusal reasons', () => {
  it('say why settings would be refused, as the core does', () => {
    expect(studioProblem(hd({ quad: true, model: 'Nexus-v1.0-20260214' }))).toBe(
      'Smart Mesh P1 makes triangles only. Turn quad off.'
    );
    expect(studioProblem(hd({ symmetry: true }))).toBe(
      'Only Smart Mesh P2 takes symmetry. Turn it off.'
    );
    expect(studioProblem(hd({ model: 'v3.0-20250812', geometryQuality: 'detailed' }))).toBe(
      'Detailed geometry is for HD Model v3.1 only.'
    );
    expect(studioProblem(hd({ faceLimit: 300 }))).toBe(
      'HD Model v3.1 with triangles takes a polycount from 500 to 1,000,000, or Auto.'
    );
    expect(studioProblem(hd({ faceLimit: 30_000 }))).toBeNull();
  });
});

describe('Tripo Studio settings from a Tripo preset', () => {
  it('map a model and leave a face limit Studio would refuse to Tripo', () => {
    expect(studioModelFromApi('v3.1-20260211')).toBe('v3.1-20260211');
    expect(studioModelFromApi('v3.0-20250812')).toBe('v3.0-20250812');
    expect(studioModelFromApi('v2.5-20250123')).toBe('v2.5-20250123');
    expect(studioModelFromApi('P1-20260311')).toBe('Nexus-v1.0-20260214');
    expect(studioModelFromApi('P2-20260801')).toBe('Nexus-v2.0-20260801');
    const preset = { ...presets.tripo.prop, model: 'P1-20260311', faceLimit: 48 };
    expect(studioFromPreset(preset, 'prop')).toMatchObject({
      model: 'Nexus-v1.0-20260214',
      faceLimit: 0,
    });
  });

  it('turn Remove lighting on with a texture and rig only a rigged character', () => {
    const both = studioDefaultsFor(presets.tripo);
    expect(both.prop).toMatchObject({ delight: true, rig: null });
    const rigged = { ...presets.tripo.character, rig: true, animations: ['preset:walk'] };
    expect(studioFromPreset(rigged, 'character').rig).toMatchObject({
      topology: 'biped',
      animations: ['preset:walk'],
    });
    expect(studioFromPreset(rigged, 'prop').rig).toBeNull();
    expect(studioFromPreset({ ...rigged, texture: false }, 'character')).toMatchObject({
      pbr: false,
      delight: false,
    });
  });
});

describe('Tripo Studio words', () => {
  it('sum a send up in a line and name a step', () => {
    expect(
      studioSettingsSummary(
        hd({
          faceLimit: 50_000,
          rig: { topology: 'biped', spec: 'mixamo', animations: [] },
        })
      )
    ).toBe('Tripo Studio HD Model v3.1, 50,000 faces, 2K, PBR, rig (Mixamo)');
    expect(studioSettingsSummary(hd({ texture: false }))).toBe(
      'Tripo Studio HD Model v3.1, auto polycount (60,000 faces), no texture'
    );
    // Auto asks for the workspace budget, half of it in quads, within the model's range.
    expect(studioSettingsSummary(hd({ texture: false }), 40_000)).toContain(
      'auto polycount (40,000 faces)'
    );
    expect(studioBudgetFaces(hd({ quad: true }), 60_000)).toBe(30_000);
    expect(studioBudgetFaces(hd({ model: 'Nexus-v1.0-20260214' }), 60_000)).toBe(20_000);
    expect(studioBudgetFaces(hd({ model: 'Nexus-v2.0-20260801', quad: true }), 60_000)).toBe(
      25_000
    );
    expect(studioBudgetFaces(hd({}), 300)).toBe(500);
    expect(stepLabel({ kind: 'model', motion: null })).toBe('Model');
    expect(stepLabel({ kind: 'rig', motion: null })).toBe('Rig');
    expect(stepLabel({ kind: 'retarget', motion: 'preset:biped:walk' })).toBe('Animation: walk');
  });
});
