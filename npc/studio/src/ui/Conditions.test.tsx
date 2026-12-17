// @vitest-environment jsdom
import { useState } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { Conditions } from './Conditions';

afterEach(cleanup);

function Harness({ start }: { start: string[] }) {
  const [v, setV] = useState(start);
  return (
    <>
      <Conditions value={v} onChange={setV} needs={['social']} places={['depot']} />
      <output data-testid="out">{v.join(' | ')}</output>
    </>
  );
}
const out = () => screen.getByTestId('out').textContent;

describe('Conditions', () => {
  it('builds a condition with lists, and keeps one it cannot say as text', () => {
    render(<Harness start={['has.quest']} />);
    expect((screen.getByLabelText('autre (texte)') as HTMLInputElement).value).toBe('has.quest');
    fireEvent.click(screen.getByText('+ Condition'));
    expect(out()).toBe('has.quest | need.social < 50');
    fireEvent.change(screen.getByLabelText('Valeur'), { target: { value: '20' } });
    fireEvent.change(screen.getByLabelText('Comparaison'), { target: { value: '>' } });
    expect(out()).toBe('has.quest | need.social > 20');
  });

  it('changes a row to a place, and removes it', () => {
    render(<Harness start={['need.social < 40']} />);
    fireEvent.change(screen.getByLabelText('Genre de condition'), { target: { value: 'at' } });
    expect(out()).toBe('at.depot');
    fireEvent.change(screen.getByLabelText('Position'), { target: { value: 'not' } });
    expect(out()).toBe('!at.depot');
    fireEvent.click(screen.getByTitle('Retirer'));
    expect(out()).toBe('');
    expect(screen.getByText('Toujours (aucune condition).')).toBeTruthy();
  });
});
