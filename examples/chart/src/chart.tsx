import { windows } from '@qordia/platform';
import { useFdc3Context, useIntentListener, useUserChannel } from '@qordia/react';
import { useEffect, useState } from 'react';

/** The last 12 sessions, in a 300 by 120 box. */
const LINE = '0,110 27,86 55,97 82,64 109,51 136,64 164,40 191,25 218,32 245,10 273,19 300,23';

/** A made-up price for `ticker`, the same one the price ladder shows. */
const price = (ticker: string): number =>
  50 + (Array.from(ticker, (c) => c.charCodeAt(0)).reduce((sum, code) => sum + code, 0) % 400);

export function Chart() {
  const [ticker, setTicker] = useState('AAPL');
  const [problem, setProblem] = useState('');
  const shared = useFdc3Context('fdc3.instrument');
  const channel = useUserChannel();

  // The instrument other apps share on the user channel, and the one raised to chart.
  const show = (context: { id?: { ticker?: string } }): void => {
    setTicker(context.id?.ticker ?? 'AAPL');
  };
  useIntentListener('ViewChart', show);
  useEffect(() => {
    if (shared) {
      show(shared.context);
    }
  }, [shared]);

  /** Opens the price ladder to the right of this window. */
  async function openLadder(): Promise<void> {
    setProblem('');
    try {
      const { position, size } = await windows.current();
      await windows.open('ladder', { position: { x: position.x + size.width, y: position.y } });
    } catch (error) {
      setProblem(String(error));
    }
  }

  const last = price(ticker);
  return (
    <>
      <h1>{ticker}</h1>
      <svg viewBox="0 0 300 120" role="img" aria-label={`${ticker} price, last 12 sessions`}>
        <polyline points={LINE} />
      </svg>
      <button onClick={() => void openLadder()}>Price ladder</button>
      <p id="status">
        Low {(last * 0.96).toFixed(2)}, high {(last * 1.006).toFixed(2)}, on{' '}
        {channel?.displayMetadata?.name ?? 'no channel'}
      </p>
      <p role="alert">{problem}</p>
    </>
  );
}
