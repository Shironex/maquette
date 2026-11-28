import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { CostEstimate } from '.';

describe('the cost estimate', () => {
  it('reads as about so many credits', () => {
    render(<CostEstimate credits={1240} />);
    expect(screen.getByText('About 1,240 credits')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'About this estimate' })).toBeInTheDocument();
  });

  it('says a Studio estimate comes out of the subscription', () => {
    render(<CostEstimate credits={35} studio />);
    expect(screen.getByText('About 35 credits, Studio subscription')).toBeInTheDocument();
  });

  it('shows nothing for a send that spends nothing', () => {
    const { container } = render(<CostEstimate credits={null} />);
    expect(container).toBeEmptyDOMElement();
  });
});
