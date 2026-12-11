export interface AudioFixtureOptions {
  title?: string;
  artist?: string;
  album?: string;
  lyrics?: string;
  extraLyrics?: Array<{ key: string; value: string }>;
}

/** Generates a valid minimal 16-bit 44.1kHz mono RIFF/WAVE buffer. */
export function createWavBuffer(durationMs = 100): Buffer {
  const sampleRate = 44100;
  const numSamples = Math.max(100, Math.round((sampleRate * durationMs) / 1000));
  const dataSize = numSamples * 2;
  const buf = Buffer.alloc(44 + dataSize);

  buf.write('RIFF', 0, 'ascii');
  buf.writeUInt32LE(36 + dataSize, 4);
  buf.write('WAVE', 8, 'ascii');
  buf.write('fmt ', 12, 'ascii');
  buf.writeUInt32LE(16, 16);
  buf.writeUInt16LE(1, 20); // PCM
  buf.writeUInt16LE(1, 22); // mono
  buf.writeUInt32LE(sampleRate, 24);
  buf.writeUInt32LE(sampleRate * 2, 28);
  buf.writeUInt16LE(2, 32);
  buf.writeUInt16LE(16, 34);
  buf.write('data', 36, 'ascii');
  buf.writeUInt32LE(dataSize, 40);
  return buf;
}

function encodeVorbisCommentBlock(comments: string[], isLast: boolean): Buffer {
  const vendor = Buffer.from('LyricsEmbedder3', 'utf8');
  const parts: Buffer[] = [];
  const vendorLen = Buffer.alloc(4);
  vendorLen.writeUInt32LE(vendor.length, 0);
  parts.push(vendorLen, vendor);

  const countBuf = Buffer.alloc(4);
  countBuf.writeUInt32LE(comments.length, 0);
  parts.push(countBuf);

  for (const comment of comments) {
    const cBuf = Buffer.from(comment, 'utf8');
    const cLen = Buffer.alloc(4);
    cLen.writeUInt32LE(cBuf.length, 0);
    parts.push(cLen, cBuf);
  }

  const body = Buffer.concat(parts);
  const header = Buffer.alloc(4);
  header[0] = (isLast ? 0x80 : 0x00) | 0x04; // VORBIS_COMMENT type = 4
  header[1] = (body.length >> 16) & 0xff;
  header[2] = (body.length >> 8) & 0xff;
  header[3] = body.length & 0xff;
  return Buffer.concat([header, body]);
}

/** Generates a valid minimal FLAC buffer with STREAMINFO and optional VORBIS_COMMENT tags. */
export function createFlacBuffer(options: AudioFixtureOptions = {}): Buffer {
  const comments: string[] = [];
  if (options.title) comments.push(`TITLE=${options.title}`);
  if (options.artist) comments.push(`ARTIST=${options.artist}`);
  if (options.album) comments.push(`ALBUM=${options.album}`);
  if (options.lyrics) comments.push(`LYRICS=${options.lyrics}`);
  for (const extra of options.extraLyrics ?? []) {
    comments.push(`${extra.key}=${extra.value}`);
  }

  const hasVorbis = comments.length > 0;
  const streamInfo = Buffer.alloc(34);
  streamInfo.writeUInt16BE(4096, 0);
  streamInfo.writeUInt16BE(4096, 2);
  const packedTop =
    (BigInt(44100) << 44n) |
    (0n << 41n) |
    (15n << 36n) |
    44100n;
  streamInfo.writeBigUInt64BE(packedTop, 10);

  const streamHeader = Buffer.from([hasVorbis ? 0x00 : 0x80, 0x00, 0x00, 0x22]);
  const chunks: Buffer[] = [Buffer.from('fLaC', 'ascii'), streamHeader, streamInfo];
  if (hasVorbis) {
    chunks.push(encodeVorbisCommentBlock(comments, true));
  }
  return Buffer.concat(chunks);
}

function encodeSyncsafe32(value: number): Buffer {
  return Buffer.from([
    (value >> 21) & 0x7f,
    (value >> 14) & 0x7f,
    (value >> 7) & 0x7f,
    value & 0x7f,
  ]);
}

function buildId3TextFrame(frameId: string, text: string): Buffer {
  const textBytes = Buffer.from(text, 'utf8');
  const payload = Buffer.concat([Buffer.from([0x03]), textBytes]); // 0x03 = UTF-8
  const header = Buffer.alloc(10);
  header.write(frameId, 0, 'ascii');
  header.writeUInt32BE(payload.length, 4);
  return Buffer.concat([header, payload]);
}

function buildId3UsltFrame(description: string, lyrics: string): Buffer {
  const descBuf = Buffer.from(description, 'utf8');
  const textBuf = Buffer.from(lyrics, 'utf8');
  const payload = Buffer.concat([
    Buffer.from([0x03]), // UTF-8
    Buffer.from('eng', 'ascii'),
    descBuf,
    Buffer.from([0x00]),
    textBuf,
  ]);
  const header = Buffer.alloc(10);
  header.write('USLT', 0, 'ascii');
  header.writeUInt32BE(payload.length, 4);
  return Buffer.concat([header, payload]);
}

/** Generates a valid minimal MP3 buffer (optional ID3v2.3 frames + MPEG-1 Layer III frames). */
export function createMp3Buffer(
  options: AudioFixtureOptions & { usltFrames?: Array<{ description: string; text: string }> } = {},
): Buffer {
  const frames: Buffer[] = [];
  if (options.title) frames.push(buildId3TextFrame('TIT2', options.title));
  if (options.artist) frames.push(buildId3TextFrame('TPE1', options.artist));
  if (options.album) frames.push(buildId3TextFrame('TALB', options.album));
  if (options.lyrics) frames.push(buildId3UsltFrame('', options.lyrics));
  for (const uslt of options.usltFrames ?? []) {
    frames.push(buildId3UsltFrame(uslt.description, uslt.text));
  }

  const chunks: Buffer[] = [];
  if (frames.length > 0) {
    const framesBuf = Buffer.concat(frames);
    const id3Header = Buffer.concat([
      Buffer.from('ID3', 'ascii'),
      Buffer.from([0x03, 0x00, 0x00]),
      encodeSyncsafe32(framesBuf.length),
    ]);
    chunks.push(id3Header, framesBuf);
  }

  // 40 MPEG-1 Layer III frames at 128kbps 44.1kHz (417 bytes each -> ~1.04s)
  const frameHeader = Buffer.from([0xff, 0xfb, 0x90, 0x00]);
  const singleFrame = Buffer.alloc(417);
  frameHeader.copy(singleFrame, 0);
  for (let i = 0; i < 40; i += 1) {
    chunks.push(singleFrame);
  }

  return Buffer.concat(chunks);
}

const OGG_CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i += 1) {
    let r = i << 24;
    for (let j = 0; j < 8; j += 1) {
      r = (r & 0x80000000) !== 0 ? ((r << 1) ^ 0x04c11db7) >>> 0 : (r << 1) >>> 0;
    }
    table[i] = r >>> 0;
  }
  return table;
})();

function oggCrc32(buf: Buffer): number {
  let crc = 0;
  for (let i = 0; i < buf.length; i += 1) {
    crc = ((crc << 8) ^ OGG_CRC_TABLE[((crc >>> 24) ^ buf[i]!) & 0xff]!) >>> 0;
  }
  return crc >>> 0;
}

function buildOggPage(
  packet: Buffer,
  headerType: number,
  granulePos: bigint,
  serial: number,
  pageSeq: number,
): Buffer {
  const segments: number[] = [];
  let remaining = packet.length;
  while (remaining >= 255) {
    segments.push(255);
    remaining -= 255;
  }
  segments.push(remaining);

  const header = Buffer.alloc(27 + segments.length);
  header.write('OggS', 0, 'ascii');
  header[4] = 0; // version
  header[5] = headerType;
  header.writeBigInt64LE(granulePos, 6);
  header.writeUInt32LE(serial, 14);
  header.writeUInt32LE(pageSeq, 18);
  header.writeUInt32LE(0, 22); // CRC placeholder
  header[26] = segments.length;
  for (let i = 0; i < segments.length; i += 1) {
    header[27 + i] = segments[i]!;
  }

  const page = Buffer.concat([header, packet]);
  page.writeUInt32LE(oggCrc32(page), 22);
  return page;
}

/** Generates a valid minimal Ogg/Opus buffer with OpusHead, OpusTags, and 1 EOS frame. */
export function createOpusBuffer(options: AudioFixtureOptions = {}): Buffer {
  const opusHead = Buffer.alloc(19);
  opusHead.write('OpusHead', 0, 'ascii');
  opusHead[8] = 1; // version
  opusHead[9] = 1; // mono
  opusHead.writeUInt16LE(312, 10); // pre-skip
  opusHead.writeUInt32LE(48000, 12); // input sample rate
  opusHead.writeInt16LE(0, 16); // output gain
  opusHead[18] = 0; // channel mapping family

  const comments: string[] = [];
  if (options.title) comments.push(`TITLE=${options.title}`);
  if (options.artist) comments.push(`ARTIST=${options.artist}`);
  if (options.album) comments.push(`ALBUM=${options.album}`);
  if (options.lyrics) comments.push(`LYRICS=${options.lyrics}`);
  for (const extra of options.extraLyrics ?? []) {
    comments.push(`${extra.key}=${extra.value}`);
  }

  const vendor = Buffer.from('LyricsEmbedder3', 'utf8');
  const tagParts: Buffer[] = [Buffer.from('OpusTags', 'ascii')];
  const vLen = Buffer.alloc(4);
  vLen.writeUInt32LE(vendor.length, 0);
  tagParts.push(vLen, vendor);
  const cCount = Buffer.alloc(4);
  cCount.writeUInt32LE(comments.length, 0);
  tagParts.push(cCount);
  for (const c of comments) {
    const cBuf = Buffer.from(c, 'utf8');
    const cLen = Buffer.alloc(4);
    cLen.writeUInt32LE(cBuf.length, 0);
    tagParts.push(cLen, cBuf);
  }
  const opusTags = Buffer.concat(tagParts);

  const audioPacket = Buffer.from([0xf8, 0xff, 0xfe]);

  return Buffer.concat([
    buildOggPage(opusHead, 0x02, 0n, 1, 0),
    buildOggPage(opusTags, 0x00, 0n, 1, 1),
    buildOggPage(audioPacket, 0x04, 48000n, 1, 2),
  ]);
}

function mp4Box(type: string, ...contents: Buffer[]): Buffer {
  const body = Buffer.concat(contents);
  const header = Buffer.alloc(8);
  header.writeUInt32BE(8 + body.length, 0);
  header.write(type, 4, 'ascii');
  return Buffer.concat([header, body]);
}

function mp4FullBox(type: string, version: number, flags: number, ...contents: Buffer[]): Buffer {
  const vf = Buffer.alloc(4);
  vf[0] = version & 0xff;
  vf[1] = (flags >> 16) & 0xff;
  vf[2] = (flags >> 8) & 0xff;
  vf[3] = flags & 0xff;
  return mp4Box(type, vf, ...contents);
}

function mp4IlstTextItem(atomTypeLatin1: string, text: string): Buffer {
  const dataBox = mp4FullBox('data', 0, 1, Buffer.alloc(4), Buffer.from(text, 'utf8'));
  const body = dataBox;
  const header = Buffer.alloc(8);
  header.writeUInt32BE(8 + body.length, 0);
  header.write(atomTypeLatin1, 4, 'latin1');
  return Buffer.concat([header, body]);
}

function mp4IlstFreeformItem(mean: string, name: string, text: string): Buffer {
  const meanBox = mp4FullBox('mean', 0, 0, Buffer.from(mean, 'utf8'));
  const nameBox = mp4FullBox('name', 0, 0, Buffer.from(name, 'utf8'));
  const dataBox = mp4FullBox('data', 0, 1, Buffer.alloc(4), Buffer.from(text, 'utf8'));
  return mp4Box('----', meanBox, nameBox, dataBox);
}

/** Generates a valid minimal M4A/MP4 audio container with optional standard and freeform tags. */
export function createM4aBuffer(
  options: AudioFixtureOptions & {
    freeformAtoms?: Array<{ mean: string; name: string; value: string }>;
  } = {},
): Buffer {
  const ftyp = mp4Box(
    'ftyp',
    Buffer.from('M4A ', 'ascii'),
    Buffer.alloc(4),
    Buffer.from('M4A ', 'ascii'),
    Buffer.from('mp42', 'ascii'),
    Buffer.from('isom', 'ascii'),
  );

  // mvhd: 96 bytes payload after version+flags (total 108 bytes box)
  const mvhdBody = Buffer.alloc(96);
  mvhdBody.writeUInt32BE(44100, 8); // timescale
  mvhdBody.writeUInt32BE(44100, 12); // duration (1s)
  mvhdBody.writeUInt32BE(0x00010000, 16); // rate 1.0
  mvhdBody.writeUInt16BE(0x0100, 20); // volume 1.0
  // identity matrix at offset 32..67 (36 bytes): a=0x00010000, d=0x00010000, w=0x40000000
  mvhdBody.writeUInt32BE(0x00010000, 32);
  mvhdBody.writeUInt32BE(0x00010000, 48);
  mvhdBody.writeUInt32BE(0x40000000, 64);
  mvhdBody.writeUInt32BE(2, 92); // next track ID
  const mvhd = mp4FullBox('mvhd', 0, 0, mvhdBody);

  const tkhdBody = Buffer.alloc(80);
  tkhdBody.writeUInt32BE(1, 8); // trackId
  tkhdBody.writeUInt32BE(44100, 16); // duration
  tkhdBody.writeUInt16BE(0x0100, 32); // volume
  tkhdBody.writeUInt32BE(0x00010000, 36);
  tkhdBody.writeUInt32BE(0x00010000, 52);
  tkhdBody.writeUInt32BE(0x40000000, 68);
  const tkhd = mp4FullBox('tkhd', 0, 7, tkhdBody);

  const mdhdBody = Buffer.alloc(20);
  mdhdBody.writeUInt32BE(44100, 8); // timescale
  mdhdBody.writeUInt32BE(44100, 12); // duration
  mdhdBody.writeUInt16BE(0x55c4, 16); // 'und'
  const mdhd = mp4FullBox('mdhd', 0, 0, mdhdBody);

  const hdlrSound = mp4FullBox(
    'hdlr',
    0,
    0,
    Buffer.alloc(4),
    Buffer.from('soun', 'ascii'),
    Buffer.alloc(12),
    Buffer.from('SoundHandler\0', 'utf8'),
  );

  const smhd = mp4FullBox('smhd', 0, 0, Buffer.alloc(4));
  const urlBox = mp4FullBox('url ', 0, 1);
  const drefCount = Buffer.alloc(4);
  drefCount.writeUInt32BE(1, 0);
  const dref = mp4FullBox('dref', 0, 0, drefCount, urlBox);
  const dinf = mp4Box('dinf', dref);

  // Minimal esds descriptor specifying AAC-LC (0x40)
  const esdsPayload = Buffer.from([
    0x03, 0x19, 0x00, 0x01, 0x00,
    0x04, 0x11, 0x40, 0x15, 0x00, 0x00, 0x00, 0x00, 0x01, 0xf4, 0x00, 0x00, 0x01, 0xf4, 0x00,
    0x05, 0x02, 0x12, 0x10,
    0x06, 0x01, 0x02,
  ]);
  const esds = mp4FullBox('esds', 0, 0, esdsPayload);

  const mp4aHeader = Buffer.alloc(28);
  mp4aHeader.writeUInt16BE(1, 6); // data_reference_index = 1
  mp4aHeader.writeUInt16BE(2, 16); // channels = 2
  mp4aHeader.writeUInt16BE(16, 18); // sample size = 16
  mp4aHeader.writeUInt32BE((44100 << 16) >>> 0, 24); // sampleRate fixed 16.16
  const mp4a = mp4Box('mp4a', mp4aHeader, esds);

  const stsdCount = Buffer.alloc(4);
  stsdCount.writeUInt32BE(1, 0);
  const stsd = mp4FullBox('stsd', 0, 0, stsdCount, mp4a);

  const sttsBody = Buffer.alloc(12);
  sttsBody.writeUInt32BE(1, 0);
  sttsBody.writeUInt32BE(1, 4);
  sttsBody.writeUInt32BE(44100, 8);
  const stts = mp4FullBox('stts', 0, 0, sttsBody);

  const stscBody = Buffer.alloc(16);
  stscBody.writeUInt32BE(1, 0);
  stscBody.writeUInt32BE(1, 4);
  stscBody.writeUInt32BE(1, 8);
  stscBody.writeUInt32BE(1, 12);
  const stsc = mp4FullBox('stsc', 0, 0, stscBody);

  const stszBody = Buffer.alloc(12);
  stszBody.writeUInt32BE(8, 0); // constant sample size = 8
  stszBody.writeUInt32BE(1, 4); // sample count = 1
  const stsz = mp4FullBox('stsz', 0, 0, stszBody);

  // Build ilst if tags provided
  const ilstItems: Buffer[] = [];
  if (options.title) ilstItems.push(mp4IlstTextItem('\u00a9nam', options.title));
  if (options.artist) ilstItems.push(mp4IlstTextItem('\u00a9ART', options.artist));
  if (options.album) ilstItems.push(mp4IlstTextItem('\u00a9alb', options.album));
  if (options.lyrics) ilstItems.push(mp4IlstTextItem('\u00a9lyr', options.lyrics));
  for (const atom of options.freeformAtoms ?? []) {
    ilstItems.push(mp4IlstFreeformItem(atom.mean, atom.name, atom.value));
  }

  const hdlrMdir = mp4FullBox(
    'hdlr',
    0,
    0,
    Buffer.alloc(4),
    Buffer.from('mdir', 'ascii'),
    Buffer.from('appl', 'ascii'),
    Buffer.alloc(9),
  );
  const ilst = mp4Box('ilst', ...ilstItems);
  const meta = mp4FullBox('meta', 0, 0, hdlrMdir, ilst);
  const udta = mp4Box('udta', meta);

  const buildMoovWithOffset = (chunkOffset: number): Buffer => {
    const stcoBody = Buffer.alloc(8);
    stcoBody.writeUInt32BE(1, 0);
    stcoBody.writeUInt32BE(chunkOffset, 4);
    const stco = mp4FullBox('stco', 0, 0, stcoBody);
    const stbl = mp4Box('stbl', stsd, stts, stsc, stsz, stco);
    const minf = mp4Box('minf', smhd, dinf, stbl);
    const mdia = mp4Box('mdia', mdhd, hdlrSound, minf);
    const trak = mp4Box('trak', tkhd, mdia);
    return mp4Box('moov', mvhd, trak, udta);
  };

  const draftMoov = buildMoovWithOffset(0);
  const mdatDataOffset = ftyp.length + draftMoov.length + 8;
  const finalMoov = buildMoovWithOffset(mdatDataOffset);
  const mdat = mp4Box('mdat', Buffer.alloc(8));

  return Buffer.concat([ftyp, finalMoov, mdat]);
}
