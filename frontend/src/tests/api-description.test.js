import { describe, it, expect, vi, beforeEach } from 'vitest';
import { readDescription, readText } from '../lib/api-description.js';
import { readOpenApi, readWsdl } from '../lib/api.js';

vi.mock('../lib/api.js');
beforeEach(() => vi.clearAllMocks());

const latin1 = (text) => Uint8Array.from(text, (c) => c.charCodeAt(0));
const utf16 = (text, little) =>
  Uint8Array.from([...text].flatMap((c) => (little ? [c.charCodeAt(0), 0] : [0, c.charCodeAt(0)])));
const file = (bytes) => ({ arrayBuffer: async () => bytes.buffer });

describe('readText', () => {
  it.each([
    ['UTF-8', new TextEncoder().encode('title: été'), 'title: été'],
    ['UTF-8 with its mark', new TextEncoder().encode('\ufeff<a>é</a>'), '<a>é</a>'],
    [
      'the encoding XML declares',
      latin1('<?xml version="1.0" encoding="ISO-8859-1"?><a>é</a>'),
      '<?xml version="1.0" encoding="ISO-8859-1"?><a>é</a>',
    ],
    [
      'an encoding nobody knows',
      latin1("<?xml version='1.0' encoding='x-none'?><a/>"),
      "<?xml version='1.0' encoding='x-none'?><a/>",
    ],
    [
      'UTF-8 that says it is UTF-16, as some .NET programs write it',
      new TextEncoder().encode('<?xml version="1.0" encoding="utf-16"?><a>é</a>'),
      '<?xml version="1.0" encoding="utf-16"?><a>é</a>',
    ],
    ['UTF-16 without a mark', utf16('<a>é</a>', true), '<a>é</a>'],
    ['UTF-16 the other way round', utf16('<a>é</a>', false), '<a>é</a>'],
    ['UTF-16 with its mark', Uint8Array.from([0xff, 0xfe, 0x3c, 0, 0xe9, 0]), '<é'],
    ['an empty file', new Uint8Array(0), ''],
  ])('reads %s', async (_, bytes, text) => {
    expect(await readText(file(bytes))).toBe(text);
  });
});

describe('readDescription', () => {
  it('sends XML with every file, and anything else alone', async () => {
    const files = [
      { name: 'types.xsd', text: '\n<xs:schema/>' },
      { name: 'service.wsdl', text: '<definitions/>' },
    ];
    await readDescription(files);
    expect(readWsdl).toHaveBeenCalledWith(files);
    expect(readOpenApi).not.toHaveBeenCalled();
    await readDescription([{ name: 'api.yaml', text: 'openapi: 3.0.0' }]);
    expect(readOpenApi).toHaveBeenCalledWith('openapi: 3.0.0');
  });

  it('refuses several files of which none is XML', async () => {
    const files = ['a', 'b'].map((name) => ({ name, text: '{}' }));
    await expect(readDescription(files)).rejects.toThrow('choose one file');
    expect(readOpenApi).not.toHaveBeenCalled();
  });
});
