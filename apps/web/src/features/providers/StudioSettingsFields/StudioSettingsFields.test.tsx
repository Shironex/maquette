import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { PresetVariant, TripoStudioSettings } from '@/ipc/client';
import { defaultConfig } from '@/ipc/mock/fixtures';
import { studioFromPreset } from '@/state/studio-send';
import { clearMocks, openMockWorkspace } from '@/test/mock-ipc';
import { StudioSettingsFields } from '.';
import { useHeldSettings } from './StudioSettingsFields.hooks';

afterEach(() => clearMocks());

const presets = defaultConfig().providers;

/** The fields over real state, so a change reads back as the next render. */
function Harness({
  start,
  variant,
  seen,
}: {
  start: TripoStudioSettings;
  variant: PresetVariant;
  seen: (value: TripoStudioSettings) => void;
}) {
  const [value, setValue] = useHeldSettings(start);
  return (
    <StudioSettingsFields
      value={value}
      variant={variant}
      onChange={next => {
        seen(next);
        setValue(next);
      }}
    />
  );
}

function fields(variant: PresetVariant = 'prop', patch: Partial<TripoStudioSettings> = {}) {
  const seen = vi.fn();
  const start = { ...studioFromPreset(presets.tripo[variant], variant), faceLimit: 0, ...patch };
  render(<Harness start={start} variant={variant} seen={seen} />);
  return seen;
}

const last = (seen: ReturnType<typeof vi.fn>): TripoStudioSettings =>
  seen.mock.lastCall?.[0] as TripoStudioSettings;

describe('the Tripo Studio settings fields', () => {
  it('list the models by Studio name', () => {
    fields();
    const model = screen.getByRole('combobox', { name: 'Studio model' });
    expect([...model.querySelectorAll('option')].map(o => o.textContent)).toEqual([
      'HD Model v3.1',
      'HD Model v3.0',
      'HD Model v2.5',
      'Smart Mesh P2',
      'Smart Mesh P1',
    ]);
  });

  it('take geometry on HD v3.1 only', async () => {
    const seen = fields();
    const geometry = screen.getByRole('combobox', { name: 'Geometry' });
    expect(geometry).toBeEnabled();
    await userEvent.selectOptions(geometry, 'Detailed');
    expect(last(seen).geometryQuality).toBe('detailed');
    await userEvent.selectOptions(
      screen.getByRole('combobox', { name: 'Studio model' }),
      'HD Model v3.0'
    );
    expect(last(seen)).toMatchObject({ model: 'v3.0-20250812', geometryQuality: 'standard' });
    expect(screen.getByRole('combobox', { name: 'Geometry' })).toBeDisabled();
  });

  it('make Smart Mesh P1 triangles only, with a polycount up to 20,000', async () => {
    const seen = fields('prop', { quad: true });
    await userEvent.selectOptions(
      screen.getByRole('combobox', { name: 'Studio model' }),
      'Smart Mesh P1'
    );
    expect(last(seen)).toMatchObject({ quad: false, faceLimit: 0 });
    expect(screen.getByRole('switch', { name: 'Quad' })).toBeDisabled();
    expect(screen.getByText('500 to 20,000 triangles, or Auto')).toBeInTheDocument();
    const faces = screen.getByRole('textbox', { name: 'Polycount' });
    await userEvent.clear(faces);
    await userEvent.type(faces, '90000');
    await userEvent.tab();
    expect(last(seen).faceLimit).toBe(20_000);
    await userEvent.clear(faces);
    await userEvent.type(faces, '100');
    await userEvent.tab();
    expect(last(seen).faceLimit).toBe(500);
  });

  it('show symmetry for Smart Mesh only, and turn it on for P2', async () => {
    const seen = fields();
    expect(screen.queryByRole('switch', { name: 'Symmetry' })).toBeNull();
    await userEvent.selectOptions(
      screen.getByRole('combobox', { name: 'Studio model' }),
      'Smart Mesh P1'
    );
    expect(screen.getByRole('switch', { name: 'Symmetry' })).toBeDisabled();
    await userEvent.selectOptions(
      screen.getByRole('combobox', { name: 'Studio model' }),
      'Smart Mesh P2'
    );
    const symmetry = screen.getByRole('switch', { name: 'Symmetry' });
    expect(symmetry).toBeEnabled();
    await userEvent.click(symmetry);
    expect(last(seen)).toMatchObject({ model: 'Nexus-v2.0-20260801', symmetry: true });
  });

  it('hide the texture fields when the texture is off', async () => {
    const seen = fields();
    expect(screen.getByRole('combobox', { name: 'Texture size' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'PBR' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Remove lighting' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('switch', { name: 'Texture' }));
    expect(last(seen)).toMatchObject({ texture: false, pbr: false, delight: false });
    expect(screen.queryByRole('combobox', { name: 'Texture size' })).toBeNull();
    expect(screen.queryByRole('switch', { name: 'PBR' })).toBeNull();
    expect(screen.queryByRole('switch', { name: 'Remove lighting' })).toBeNull();
    expect(screen.getByText('No texture, a plain mesh.')).toBeInTheDocument();
  });

  it('name the texture sizes 2K, 4K and 8K', () => {
    fields();
    const size = screen.getByRole('combobox', { name: 'Texture size' });
    expect([...size.querySelectorAll('option')].map(o => o.textContent)).toEqual([
      '2K',
      '4K',
      '8K',
    ]);
  });

  it('give a rig to a character only', () => {
    fields('prop');
    expect(screen.queryByRole('switch', { name: 'Rig' })).toBeNull();
  });

  it('rig a character with a topology, a convention and up to five clips', async () => {
    await openMockWorkspace();
    const seen = fields('character', { rig: null });
    const rig = screen.getByRole('switch', { name: 'Rig' });
    expect(rig).not.toBeChecked();
    await userEvent.click(rig);
    expect(last(seen).rig).toEqual({ topology: 'biped', spec: 'mixamo', animations: [] });
    const convention = screen.getByRole('combobox', { name: 'Rig convention' });
    expect([...convention.querySelectorAll('option')].map(o => o.textContent)).toEqual([
      'Tripo',
      'Mixamo',
      'ActorCore',
      'Unity',
      'Unreal',
      'VRM',
    ]);
    await userEvent.selectOptions(convention, 'Unreal');
    await userEvent.selectOptions(
      screen.getByRole('combobox', { name: 'Rig topology' }),
      'Quadruped'
    );
    expect(last(seen).rig).toMatchObject({ topology: 'quadruped', spec: 'unreal' });
    for (const clip of ['Idle', 'Walk', 'Run', 'Jump', 'Turn', 'Fall'])
      await userEvent.click(screen.getByRole('button', { name: clip }));
    expect(last(seen).rig?.animations).toEqual([
      'preset:idle',
      'preset:walk',
      'preset:run',
      'preset:jump',
      'preset:turn',
    ]);
    await userEvent.click(rig);
    expect(last(seen).rig).toBeNull();
  });

  it('name the controls for one asset of a batch', () => {
    const seen = vi.fn();
    render(
      <StudioSettingsFields
        name="Wolf"
        variant="character"
        value={studioFromPreset(presets.tripo.character, 'character')}
        onChange={seen}
      />
    );
    expect(screen.getByRole('combobox', { name: 'Studio model for Wolf' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Rig for Wolf' })).toBeInTheDocument();
  });
});
