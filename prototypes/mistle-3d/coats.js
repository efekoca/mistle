// The four coats in assets/art/cat.svg share the same skeleton and UVs.
// These are pigments in sRGB, before the studio's key light and cool fill.
// Stripes, muzzle and ear colours are sampled separately from the fur.
const rgb = (hex) => [hex >> 16, (hex >> 8) & 255, hex & 255];
const blue = [0x081b34, 0x073147, 0xadcadf, 0x9ab9d0, 0x496a82].map(rgb);

const ginger = {
  name: 'Sarman',
  markings: 1,
  coat: 0xf78035,
  crest: 0xffbb5b,
  stripe: 0xb8482b,
  bib: 0xfffaf1,
  flank: 0xef7837,
  throat: 0xfff6e3,
  nape: 0xffa044,
  sleeve: 0xffb25e,
  heel: 0xe27834,
  feet: 0xfff9ef,
  tail: [0xffa742, 0xe66328, 0xba421b, 0x9e321c, 0xfffaf1],
  face: [0xe86832, 0xffb95b, 0xffd077, 0xffd890, 0xffdc90, 0xc14f27, 0xffe19f],
  temple: [0x91432b, 0xc24a2d],
  ear: [0xf79243, 0xffc577],
  muzzle: [0xe1effc, 0xfff5dc, 0xaccae5],
  eyeShade: 0xb03f17,
  brow: 0xffe39b,
  cheek: 0.71,
  lid: 0x081f38,
  mouth: 0x542836,
  whiskers: 0xf9dcb6,
};

const grey = {
  ...ginger,
  name: 'Gri',
  coat: 0x888b9e,
  crest: 0xbdbecb,
  stripe: 0x3e4057,
  flank: 0x84899e,
  nape: 0xa2a6b8,
  sleeve: 0x9598a9,
  heel: 0x797b92,
  tail: [0xa9adbd, 0x696d84, 0x3d4159, 0x2f334b, 0xe7f3ff],
  face: [0x676b81, 0xbebfce, 0xd9dde5, 0xe7e8ee, 0xeef3f9, 0x64667a, 0xdde4ed],
  temple: [0x34364a, 0x4c4e64],
  ear: [0x8f92a5, 0xcacbd7],
  eyeShade: 0x43465a,
  brow: 0xe9eef9,
  whiskers: 0xe8f0f8,
};
const black = {
  name: 'Siyah',
  markings: 0.98,
  coat: 0x131520,
  crest: 0x373a49,
  stripe: 0x03040c,
  bib: 0x343649,
  flank: 0x181b29,
  throat: 0x272838,
  nape: 0x303448,
  sleeve: 0x1b1c2a,
  heel: 0x171925,
  feet: 0x303344,
  tail: [0x393c4c, 0x1a1d2a, 0x040611, 0x01020a, 0x222536],
  face: [0x1a1d2b, 0x393d52, 0x444959, 0x60667d, 0x585e77, 0x10121d, 0x434858],
  temple: [0x02040e, 0x060815],
  ear: [0x242534, 0x515773],
  muzzle: [0x464b5c, 0x5d5f68, 0x202637],
  eyeShade: 0x0d1020,
  brow: 0x66758c,
  cheek: 0.24,
  lid: 0x0b0c18,
  mouth: 0x0b0c18,
  whiskers: 0x9baac2,
};
const white = {
  ...ginger,
  name: 'Beyaz',
  markings: 0.85,
  coat: 0xb5c8e0,
  crest: 0xe4ecf6,
  stripe: 0x8394ae,
  bib: 0xe5effa,
  flank: 0xa5bbd6,
  throat: 0xe3edf9,
  nape: 0xc8dcf0,
  sleeve: 0xc5d5e6,
  heel: 0xa4b5ce,
  feet: 0xd6e3f3,
  tail: [0xdae9f8, 0x97afce, 0x859ab8, 0x607795, 0xecf4fc],
  face: [0x98b2d2, 0xe8f2fd, 0xfdfdf9, 0xfdfdf9, 0xf3f9ff, 0x9eb4cf, 0xf6faff],
  temple: [0x7d92b3, 0x8fa4be],
  ear: [0xabbfda, 0xe4eefc],
  muzzle: [0xf2f7fd, 0xfffef9, 0xb6cbe4],
  eyeShade: 0x819dbd,
  brow: 0xfffdf9,
  cheek: 0.59,
  whiskers: 0x8fa5c1,
};

const inks = ['heel', 'feet', 'lid', 'mouth', 'whiskers'];
export const coats = Object.fromEntries(
  Object.entries({ ginger, grey, black, white }).map(([id, values]) => {
    const colors = Object.fromEntries(
      Object.entries(values).map(([key, value]) => {
        if (Array.isArray(value)) return [key, value.map(rgb)];
        if (typeof value === 'number' && !inks.includes(key) && key !== 'cheek' && key !== 'markings')
          return [key, rgb(value)];
        return [key, value];
      }),
    );
    const amber = id === 'black';
    return [
      id,
      {
        ...colors,
        id,
        amber,
        iris: amber ? [0x0b0c18, 0x925038, 0xffe49a, 0xffd88f, 0xe49a5a].map(rgb) : blue,
      },
    ];
  }),
);
