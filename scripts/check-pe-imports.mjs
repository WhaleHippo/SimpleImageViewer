import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// Parse both ordinary and delay-loaded imports without relying on dumpbin being
// on PATH. Layout: https://learn.microsoft.com/windows/win32/debug/pe-format
export function readPeImports(buffer) {
  function bounds(offset, length) {
    if (!Number.isSafeInteger(offset) || offset < 0 || offset + length > buffer.length) {
      throw new Error('Truncated or invalid PE file');
    }
  }
  const u16 = (offset) => { bounds(offset, 2); return buffer.readUInt16LE(offset); };
  const u32 = (offset) => { bounds(offset, 4); return buffer.readUInt32LE(offset); };
  if (u16(0) !== 0x5a4d) throw new Error('Not a Windows executable (missing MZ header)');
  const pe = u32(0x3c);
  if (u32(pe) !== 0x00004550) throw new Error('Missing PE signature');
  const machine = u16(pe + 4);
  const sectionCount = u16(pe + 6);
  const optionalSize = u16(pe + 20);
  const optional = pe + 24;
  bounds(optional, optionalSize);
  const magic = u16(optional);
  if (magic !== 0x10b && magic !== 0x20b) throw new Error('Unsupported PE optional header');
  const directoryStart = magic === 0x20b ? 112 : 96;
  if (optionalSize < directoryStart) throw new Error('Truncated PE optional header');
  const directoryCount = u32(optional + directoryStart - 4);
  if (directoryStart + directoryCount * 8 > optionalSize) throw new Error('Invalid PE data directories');
  const headerSize = u32(optional + 60);
  const sections = [];
  for (let i = 0; i < sectionCount; i += 1) {
    const offset = optional + optionalSize + i * 40;
    bounds(offset, 40);
    const section = { rva: u32(offset + 12), size: u32(offset + 16), raw: u32(offset + 20) };
    bounds(section.raw, section.size);
    sections.push(section);
  }
  function offsetFor(rva, length = 1) {
    if (rva < headerSize && rva + length <= headerSize) {
      bounds(rva, length);
      return rva;
    }
    for (const section of sections) {
      const delta = rva - section.rva;
      if (delta >= 0 && delta + length <= section.size) {
        const offset = section.raw + delta;
        bounds(offset, length);
        return offset;
      }
    }
    throw new Error(`PE address 0x${rva.toString(16)} is outside file-backed sections`);
  }
  function dllName(rva) {
    const bytes = [];
    for (let i = 0; i < 260; i += 1) {
      const value = buffer[offsetFor(rva + i)];
      if (value === 0) {
        const name = Buffer.from(bytes).toString('ascii').toLowerCase();
        if (!/^[a-z0-9_.-]+\.(?:dll|drv)$/.test(name)) throw new Error('Invalid imported DLL name');
        return name;
      }
      if (value > 0x7f) throw new Error('Invalid imported DLL name');
      bytes.push(value);
    }
    throw new Error('Unterminated imported DLL name');
  }
  function importsFrom(directoryIndex, descriptorSize, nameOffset, delay = false) {
    if (directoryCount <= directoryIndex) return [];
    const entry = optional + directoryStart + directoryIndex * 8;
    const rva = u32(entry);
    const size = u32(entry + 4);
    if (rva === 0 && size === 0) return [];
    if (rva === 0 || size < descriptorSize) throw new Error('Invalid PE import directory');
    const names = [];
    for (let position = 0; position + descriptorSize <= size; position += descriptorSize) {
      const descriptor = offsetFor(rva + position, descriptorSize);
      if (buffer.subarray(descriptor, descriptor + descriptorSize).every((value) => value === 0)) {
        return names;
      }
      // Modern MSVC uses relative addresses; rejecting an unfamiliar descriptor
      // is safer than silently omitting any dependencies from verification.
      if (delay && u32(descriptor) !== 1) throw new Error('Unsupported delay-import address format');
      names.push(dllName(u32(descriptor + nameOffset)));
    }
    throw new Error('Unterminated PE import directory');
  }
  const imports = [...new Set(importsFrom(1, 20, 12))].sort();
  const delayImports = [...new Set(importsFrom(13, 32, 4, true))].sort();
  return { machine, imports, delayImports };
}

// Windows 10/11 operating-system DLLs only. In particular, the WebView2 loader
// and Microsoft C/C++ runtimes must not become sidecar DLL dependencies.
const systemDlls = new Set([
  'advapi32.dll', 'avrt.dll', 'bcrypt.dll', 'bcryptprimitives.dll', 'cfgmgr32.dll',
  'combase.dll', 'comctl32.dll', 'comdlg32.dll', 'crypt32.dll', 'd2d1.dll', 'd3d11.dll',
  'd3d12.dll', 'dcomp.dll', 'dbghelp.dll', 'dnsapi.dll', 'dwmapi.dll', 'dwrite.dll',
  'dxgi.dll', 'gdi32.dll', 'hid.dll', 'imm32.dll', 'iphlpapi.dll', 'kernel32.dll',
  'kernelbase.dll', 'mpr.dll', 'msimg32.dll', 'ncrypt.dll', 'netapi32.dll',
  'normaliz.dll', 'ntdll.dll', 'ole32.dll', 'oleaut32.dll', 'powrprof.dll',
  'propsys.dll', 'psapi.dll', 'rpcrt4.dll', 'runtimeobject.dll', 'secur32.dll',
  'setupapi.dll', 'shcore.dll', 'shell32.dll', 'shlwapi.dll', 'uiautomationcore.dll',
  'urlmon.dll', 'user32.dll', 'userenv.dll', 'uxtheme.dll', 'version.dll',
  'windowscodecs.dll', 'winhttp.dll', 'wininet.dll', 'winmm.dll', 'winspool.drv',
  'wintrust.dll', 'wldap32.dll', 'ws2_32.dll', 'wtsapi32.dll',
]);

export function verifyPortableImports(parsed) {
  if (![0x8664, 0xaa64].includes(parsed.machine)) throw new Error('Expected an x64 or ARM64 Windows executable');
  const imports = [...new Set([...parsed.imports, ...parsed.delayImports])].sort();
  if (!imports.length) throw new Error('No imports found; cannot validate this executable');
  const unsupported = imports.filter((name) => {
    if (/^(webview2loader|msvcrt|ucrtbase|ucrtbased|vcruntime\d+d?|msvcp\d+d?(?:_\d+)?)\.dll$/.test(name)) return true;
    if (name.startsWith('api-ms-win-crt-')) return true;
    return !systemDlls.has(name) && !/^(?:api-ms-win-|ext-ms-win-)[a-z0-9-]+-l\d+-\d+-\d+\.dll$/.test(name);
  });
  if (unsupported.length) throw new Error(`Unexpected runtime DLL dependencies: ${unsupported.join(', ')}`);
  return imports;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const [, , executable, reportPath] = process.argv;
    if (!executable) throw new Error('Usage: node scripts/check-pe-imports.mjs EXE [REPORT.json]');
    const parsed = readPeImports(readFileSync(executable));
    const imports = verifyPortableImports(parsed);
    const report = {
      executable: resolve(executable),
      architecture: parsed.machine === 0x8664 ? 'x64' : 'arm64',
      imports: parsed.imports,
      delayImports: parsed.delayImports,
      note: 'Only direct and delay-loaded PE imports are checked. WebView2 Runtime is still required on the target PC.',
    };
    if (reportPath) writeFileSync(reportPath, `${JSON.stringify(report, null, 2)}\n`);
    console.log(`Verified ${imports.length} Windows system DLL imports; no external DLL imports.`);
    console.log(imports.join('\n'));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
