// SVG drawings are authored on a 24-unit grid. Shift the frame for artwork whose bounds are off-center.
// The play triangle keeps its optical offset.
const iconOffsets = {
  brush: [0, 0.5],
  car: [0, 1],
  check: [0, -0.5],
  clapperboard: [-0.5, -0.5],
  'cloud-lightning': [0, 0.5],
  'cloud-rain': [0, 0.5],
  coffee: [0.5, -0.5],
  droplet: [0, 0.5],
  flame: [0, 0.5],
  folder: [0, -0.5],
  'folder-open': [0, -0.5],
  folders: [0, 0.5],
  github: [-1, 0],
  house: [0, -0.5],
  laptop: [0, 0.5],
  leaf: [-0.5, -0.5],
  'log-out': [1, 0],
  'music-2': [-0.5, 0],
  projector: [0, -0.5],
  scissors: [-0.5, 0],
  sprout: [-0.5, 0],
  star: [0, -0.5],
  'volume-1': [-2.5, 0],
  wifi: [0, 0.5],
  wrench: [0.5, -0.5],
};

window.PhoneBoxIconViewBox = (name) =>
  Object.prototype.hasOwnProperty.call(iconOffsets, name) ? iconOffsets[name].join(' ') + ' 24 24' : '0 0 24 24';
