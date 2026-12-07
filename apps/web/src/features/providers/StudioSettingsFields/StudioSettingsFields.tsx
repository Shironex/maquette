/**
 * Tripo Studio (agent): the settings of a send, in Studio's words. What a
 * model cannot take is disabled with the reason on hover, and what a switch
 * turns off is hidden, so the form only holds what the core accepts (the
 * rules live in state/studio-send.ts).
 */
import type { ReactNode } from 'react';
import { NumberField, Select, Toggle, Tooltip, cn } from '@maquette/ui';
import type { PresetVariant, TripoStudioSettings } from '@/ipc/client';
import { formatCount, formatK } from '@/lib/format';
import {
  DEFAULT_RIGGING,
  STUDIO_CONVENTIONS,
  STUDIO_GEOMETRY,
  STUDIO_MIN_FACES,
  STUDIO_MODELS,
  STUDIO_TEXTURE_SIZES,
  STUDIO_TOPOLOGIES,
  modelInfo,
  normalizeStudio,
  studioFieldRules,
} from '@/state/studio-send';
import { Group } from '../PresetFields/Group';
import { AnimationPicks } from '../PresetFields/TripoPresetFields/AnimationPicks';
import { parseFaces } from '../PresetFields/TripoPresetFields/faces';
import { useCatalog } from '../PresetFields/useCatalog';

export interface StudioSettingsFieldsProps {
  value: TripoStudioSettings;
  onChange: (value: TripoStudioSettings) => void;
  /** Only a character takes a rig. */
  variant: PresetVariant;
  /** Names the controls for one asset of a batch. */
  name?: string;
  compact?: boolean;
}

const formatFaces = (n: number) => (n === 0 ? 'Auto' : formatK(n));

/** A switch with its hover text; the span carries the tooltip, since a switch takes no ref. */
function Hinted({
  label,
  detail,
  children,
}: {
  label: string;
  detail?: string;
  children: ReactNode;
}) {
  return (
    <Tooltip label={label} detail={detail}>
      <span className="inline-flex">{children}</span>
    </Tooltip>
  );
}

export default function StudioSettingsFields({
  value,
  onChange,
  variant,
  name,
  compact,
}: StudioSettingsFieldsProps) {
  const catalog = useCatalog();
  const rules = studioFieldRules(value);
  const of = name ? ` for ${name}` : '';
  const gap = compact ? 'gap-2.5' : 'gap-3';
  const set = (patch: Partial<TripoStudioSettings>) =>
    onChange(normalizeStudio({ ...value, ...patch }, variant));
  const topology = value.quad ? 'quads' : 'triangles';
  const smart = modelInfo(value.model).mesh === 'smart';
  // Disabled controls only explain themselves on hover, so the reason is also written out.
  const reasons = [
    rules.geometry ? null : 'Detailed geometry is for HD Model v3.1.',
    rules.quad ? null : 'Smart Mesh P1 makes triangles only.',
    smart && !rules.symmetry ? 'Symmetry is for Smart Mesh P2.' : null,
  ].filter(Boolean);
  return (
    <div className="flex flex-col gap-3">
      <div className={cn('grid grid-cols-2', gap)}>
        <Select
          label="Model"
          aria-label={`Studio model${of}`}
          title={modelInfo(value.model).note}
          options={STUDIO_MODELS}
          value={value.model}
          onChange={model => set({ model })}
        />
        <NumberField
          label="Polycount"
          aria-label={`Polycount${of}`}
          title={`Faces to ask for, ${topology}. Auto asks for the workspace's triangles per model.`}
          value={value.faceLimit}
          min={0}
          max={rules.maxFaces}
          format={formatFaces}
          parse={parseFaces}
          onChange={faceLimit => set({ faceLimit })}
          hint={`${formatCount(STUDIO_MIN_FACES)} to ${formatCount(rules.maxFaces)} ${topology}, or Auto`}
        />
      </div>
      <div className={cn('grid grid-cols-2', gap)}>
        <Select
          label="Geometry"
          aria-label={`Geometry${of}`}
          title={
            rules.geometry
              ? 'Detailed spends 15 more credits for finer geometry'
              : 'Detailed geometry is for HD Model v3.1 only'
          }
          options={STUDIO_GEOMETRY}
          value={rules.geometry ? value.geometryQuality : 'standard'}
          disabled={!rules.geometry}
          onChange={geometryQuality => set({ geometryQuality })}
        />
        {value.texture ? (
          <Select
            label="Texture"
            aria-label={`Texture size${of}`}
            title="The texture size: 2K, 4K or 8K. Bigger costs more."
            options={STUDIO_TEXTURE_SIZES}
            value={value.textureQuality}
            onChange={textureQuality => set({ textureQuality })}
          />
        ) : (
          <p className="self-end pb-[9px] text-meta text-fg-mute">No texture, a plain mesh.</p>
        )}
      </div>
      <div className={cn('flex flex-wrap', compact ? 'gap-x-[22px] gap-y-2.5' : 'gap-x-6 gap-y-3')}>
        <Hinted label="Texture" detail="Off makes a mesh with no texture, PBR or lighting fix">
          <Toggle
            label="Texture"
            aria-label={`Texture${of}`}
            checked={value.texture}
            onChange={texture => set({ texture })}
          />
        </Hinted>
        {value.texture ? (
          <>
            <Hinted label="PBR" detail="Adds material maps for 5 more credits">
              <Toggle
                label="PBR"
                aria-label={`PBR${of}`}
                checked={value.pbr}
                onChange={pbr => set({ pbr })}
              />
            </Hinted>
            <Hinted
              label="Remove lighting"
              detail="Takes the light baked into the texture out, so the model lights up right in a scene"
            >
              <Toggle
                label="Remove lighting"
                aria-label={`Remove lighting${of}`}
                checked={value.delight}
                onChange={delight => set({ delight })}
              />
            </Hinted>
          </>
        ) : null}
        <Hinted
          label="Quad"
          detail={
            rules.quad ? 'Quad topology. HD adds 5 credits.' : 'Smart Mesh P1 makes triangles only'
          }
        >
          <Toggle
            label="Quad"
            aria-label={`Quad${of}`}
            checked={value.quad && rules.quad}
            disabled={!rules.quad}
            onChange={quad => set({ quad })}
          />
        </Hinted>
        {smart ? (
          <Hinted
            label="Symmetry"
            detail={rules.symmetry ? 'Mirrors the model' : 'Only Smart Mesh P2 takes symmetry'}
          >
            <Toggle
              label="Symmetry"
              aria-label={`Symmetry${of}`}
              checked={value.symmetry && rules.symmetry}
              disabled={!rules.symmetry}
              onChange={symmetry => set({ symmetry })}
            />
          </Hinted>
        ) : null}
      </div>
      {reasons.length > 0 ? <p className="text-meta text-fg-mute">{reasons.join(' ')}</p> : null}
      {variant === 'character' ? (
        <Group title="Rig and animate">
          <Hinted label="Rig" detail="After the model, the agent rigs it and retargets the clips">
            <Toggle
              label="Rig"
              aria-label={`Rig${of}`}
              checked={value.rig !== null}
              onChange={on => set({ rig: on ? (value.rig ?? DEFAULT_RIGGING) : null })}
            />
          </Hinted>
          {value.rig ? (
            <RigFields
              value={value}
              rig={value.rig}
              of={of}
              gap={gap}
              animations={catalog.tripoAnimations}
              onChange={set}
            />
          ) : null}
        </Group>
      ) : null}
    </div>
  );
}

interface RigFieldsProps {
  value: TripoStudioSettings;
  rig: NonNullable<TripoStudioSettings['rig']>;
  of: string;
  gap: string;
  animations: ReturnType<typeof useCatalog>['tripoAnimations'];
  onChange: (patch: Partial<TripoStudioSettings>) => void;
}

function RigFields({ rig, of, gap, animations, onChange }: RigFieldsProps) {
  return (
    <>
      <div className={cn('grid grid-cols-2', gap)}>
        <Select
          label="Topology"
          aria-label={`Rig topology${of}`}
          title="The skeleton shape Tripo fits"
          options={STUDIO_TOPOLOGIES}
          value={rig.topology}
          onChange={topology => onChange({ rig: { ...rig, topology } })}
        />
        <Select
          label="Convention"
          aria-label={`Rig convention${of}`}
          title="The bone names: Tripo, Mixamo, ActorCore, Unity, Unreal or VRM"
          options={STUDIO_CONVENTIONS}
          value={rig.spec}
          onChange={spec => onChange({ rig: { ...rig, spec } })}
        />
      </div>
      <div className="flex flex-col gap-1.5">
        <span className="text-meta font-medium text-fg-dim">
          Animations <span className="text-fg-mute">up to 5, no cost</span>
        </span>
        <AnimationPicks
          options={animations}
          value={rig.animations ?? []}
          onChange={next => onChange({ rig: { ...rig, animations: next } })}
        />
      </div>
    </>
  );
}
