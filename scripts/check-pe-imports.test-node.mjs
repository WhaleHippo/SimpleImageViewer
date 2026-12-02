import assert from 'node:assert/strict';
import test from 'node:test';
import { readPeImports, verifyPortableImports } from './check-pe-imports.mjs';

function fixture(imports = ['KERNEL32.dll'], delayed = [], machine = 0x8664) {
  const data = Buffer.alloc(0x1200);
  data.writeUInt16LE(0x5a4d, 0);
  data.writeUInt32LE(0x80, 0x3c);
  data.writeUInt32LE(0x4550, 0x80);
  data.writeUInt16LE(machine, 0x84);
  data.writeUInt16LE(1, 0x86);
  data.writeUInt16LE(240, 0x94);
  const optional = 0x98;
  data.writeUInt16LE(0x20b, optional);
  data.writeUInt32LE(0x200, optional + 60);
  data.writeUInt32LE(16, optional + 108);
  const section = optional + 240;
  data.writeUInt32LE(0x1000, section + 8);
  data.writeUInt32LE(0x1000, section + 12);
  data.writeUInt32LE(0x1000, section + 16);
  data.writeUInt32LE(0x200, section + 20);
  let nextName = 0x700;
  function directory(index, names, offset, descriptorSize, nameOffset, isDelay) {
    if (!names.length) return;
    const address = offset + 0xe00;
    data.writeUInt32LE(address, optional + 112 + index * 8);
    data.writeUInt32LE((names.length + 1) * descriptorSize, optional + 116 + index * 8);
    names.forEach((name, i) => {
      const descriptor = offset + i * descriptorSize;
      if (isDelay) data.writeUInt32LE(1, descriptor);
      data.writeUInt32LE(nextName + 0xe00, descriptor + nameOffset);
      data.write(`${name}\0`, nextName, 'ascii');
      nextName += name.length + 1;
    });
  }
  directory(1, imports, 0x300, 20, 12, false);
  directory(13, delayed, 0x500, 32, 4, true);
  return data;
}

test('reads and validates ordinary and delayed Windows imports', () => {
  const result = readPeImports(fixture(['KERNEL32.dll', 'USER32.dll'], ['DWMAPI.dll']));
  assert.deepEqual(result.imports, ['kernel32.dll', 'user32.dll']);
  assert.deepEqual(result.delayImports, ['dwmapi.dll']);
  assert.deepEqual(verifyPortableImports(result), ['dwmapi.dll', 'kernel32.dll', 'user32.dll']);
});

test('allows ARM64 and Windows API-set system dependencies', () => {
  const result = readPeImports(fixture(['api-ms-win-core-synch-l1-2-0.dll'], [], 0xaa64));
  assert.equal(verifyPortableImports(result).length, 1);
});

test('rejects external loader, codec and dynamic CRT DLLs, including delay loads', () => {
  for (const name of ['WebView2Loader.dll', 'VCRUNTIME140.dll', 'MSVCP140.dll', 'ucrtbase.dll', 'api-ms-win-crt-runtime-l1-1-0.dll', 'libwebp.dll']) {
    assert.throws(() => verifyPortableImports(readPeImports(fixture(['kernel32.dll'], [name]))), /Unexpected runtime DLL/);
  }
});

test('does not trust a file with no imports or an unsupported architecture', () => {
  assert.throws(() => verifyPortableImports(readPeImports(fixture([], []))), /No imports/);
  assert.throws(() => verifyPortableImports(readPeImports(fixture(['kernel32.dll'], [], 0x14c))), /Expected an x64 or ARM64/);
});

test('fails closed on missing headers and truncated section data', () => {
  assert.throws(() => readPeImports(Buffer.alloc(64)), /missing MZ/);
  assert.throws(() => readPeImports(fixture().subarray(0, 0x720)), /Truncated|outside|Unterminated/);
  const file = fixture();
  file.writeUInt32LE(500, 0x98 + 108);
  assert.throws(() => readPeImports(file), /Invalid PE data directories/);
});

test('fails closed on unterminated directories and unmapped name addresses', () => {
  const unterminated = fixture();
  unterminated.writeUInt32LE(20, 0x98 + 116 + 8);
  assert.throws(() => readPeImports(unterminated), /Unterminated PE import/);
  const invalidRva = fixture();
  invalidRva.writeUInt32LE(0x9000, 0x30c);
  assert.throws(() => readPeImports(invalidRva), /outside file-backed/);
});

test('does not silently overlook old-style delay imports', () => {
  const file = fixture(['kernel32.dll'], ['WebView2Loader.dll']);
  file.writeUInt32LE(0, 0x500);
  assert.throws(() => readPeImports(file), /Unsupported delay-import/);
});
