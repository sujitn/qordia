const trades = await (await fetch('trades.json')).json();

// Standard FDC3: works in any FDC3 3.0 desktop agent.
const fdc3 =
  window.fdc3 ??
  (await new Promise((resolve) => {
    window.addEventListener('fdc3Ready', () => resolve(window.fdc3), { once: true });
  }));
// Join before the trades can be clicked, so the first click reaches the chart.
await fdc3.joinUserChannel('fdc3.channel.1');
const status = document.querySelector('#status');
const instrument = (ticker) => ({ type: 'fdc3.instrument', id: { ticker } });

// Clicking a row shares its instrument with every app on the same user channel.
function select(row, ticker) {
  document.querySelector('.selected')?.classList.remove('selected');
  row.classList.add('selected');
  fdc3.broadcast(instrument(ticker)).catch((error) => {
    status.textContent = `${ticker} not shared: ${error.message}`;
  });
}

// "Chart" asks the desktop agent for an app to chart the instrument. When more than one
// can, the user picks one.
async function viewChart(ticker) {
  try {
    const resolution = await fdc3.raiseIntent('ViewChart', instrument(ticker));
    status.textContent = `${ticker} charted by ${resolution.source.appId}`;
  } catch (error) {
    status.textContent = `${ticker} not charted: ${error.message}`;
  }
}

const rows = trades.map((t) => {
  const row = document.createElement('tr');
  for (const value of [t.ticker, t.side, t.quantity.toLocaleString(), t.price.toFixed(2)]) {
    row.insertCell().textContent = value;
  }
  const chart = document.createElement('button');
  chart.textContent = 'Chart';
  chart.addEventListener('click', (event) => {
    event.stopPropagation();
    viewChart(t.ticker);
  });
  row.insertCell().append(chart);
  row.addEventListener('click', () => select(row, t.ticker));
  return row;
});
document.querySelector('#trades').replaceChildren(...rows);
status.textContent = `${trades.length} trades, served from ${location.origin}. Click one.`;
