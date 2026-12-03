import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { Chart } from './chart';

// Shares instruments with the other apps on the red channel.
window.fdc3?.joinUserChannel('fdc3.channel.1').catch(console.error);

const root = document.querySelector('#app');
if (root) {
  createRoot(root).render(
    <StrictMode>
      <Chart />
    </StrictMode>,
  );
}
