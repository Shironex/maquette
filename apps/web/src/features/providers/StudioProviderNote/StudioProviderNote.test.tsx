import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { StudioProviderNote } from '.';

describe('the Tripo Studio note in Settings', () => {
  it('says no key is needed and offers no key field', () => {
    render(<StudioProviderNote />);
    const note = screen.getByRole('region', { name: 'Tripo Studio (agent)' });
    expect(note).toHaveTextContent('No key needed');
    expect(note).toHaveTextContent('Tripo Studio MCP');
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(screen.queryByRole('button')).toBeNull();
  });
});
