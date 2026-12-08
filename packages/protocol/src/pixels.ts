import type { Position, Size } from './generated/index';

// Pages measure in fractions of a pixel, and the desktop in whole ones.

export const wholePosition = ({ x, y }: Position): Position => ({
  x: Math.round(x),
  y: Math.round(y),
});

export const wholeSize = ({ width, height }: Size): Size => ({
  width: Math.round(width),
  height: Math.round(height),
});
