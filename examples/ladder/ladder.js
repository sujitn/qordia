// Standard FDC3: works in any FDC3 3.0 desktop agent.
const fdc3 =
  window.fdc3 ??
  (await new Promise((resolve) => {
    window.addEventListener('fdc3Ready', () => resolve(window.fdc3), { once: true });
  }));

/** A made-up price for `ticker`, the same one the chart shows. */
const price = (ticker) => 50 + ([...ticker].reduce((sum, c) => sum + c.charCodeAt(0), 0) % 400);

/** Five made-up asks above five bids around the price of `ticker`. */
function show(ticker) {
  const mid = price(ticker);
  const rows = [2, 1.5, 1, 0.5, 0.1, -0.1, -0.5, -1, -1.5, -2].map((offset) => {
    const row = document.createElement('tr');
    row.className = offset > 0 ? 'ask' : 'bid';
    row.insertCell().textContent = (mid + offset).toFixed(2);
    row.insertCell().textContent = String(100 * Math.round(3 + Math.abs(offset) * 4));
    return row;
  });
  document.querySelector('#ticker').textContent = ticker;
  document.querySelector('#levels').replaceChildren(...rows);
  document.querySelector('#status').textContent = `Served from ${location.origin}`;
}

await fdc3.addIntentListener('ViewChart', (context) => show(context.id?.ticker ?? '?'));
