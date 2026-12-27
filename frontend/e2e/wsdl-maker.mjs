// Makes WSDL documents whose schemas use, drawn at random, what `src/server/wsdl/sample.rs` reads: the simple types and
// their facets, the ways to build a type from another, references between namespaces and files. Every schema can be
// satisfied, so every operation must get an envelope. The same seed makes the same document.
//
// What it does not draw: the SOAP encoding, `redefine`, `any` with a strict content, keys, and lists of qualified names.
const XS = 'xmlns:xs="http://www.w3.org/2001/XMLSchema"';

function random(seed) {
  let state = seed >>> 0;
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const below = (n) => Math.floor(next() * n);
  return { below, pick: (list) => list[below(list.length)], chance: (percent) => below(100) < percent };
}

const INTEGERS = {
  integer: [-1e9, 1e9],
  long: [-1e9, 1e9],
  int: [-2147483648, 2147483647],
  short: [-32768, 32767],
  byte: [-128, 127],
  nonNegativeInteger: [0, 1e9],
  positiveInteger: [1, 1e9],
  nonPositiveInteger: [-1e9, 0],
  negativeInteger: [-1e9, -1],
  unsignedLong: [0, 1e9],
  unsignedInt: [0, 4294967295],
  unsignedShort: [0, 65535],
  unsignedByte: [0, 255],
};
const OTHERS =
  'string normalizedString token language NMTOKEN Name NCName ID anyURI boolean decimal float double date dateTime time duration gYear gYearMonth gMonth gDay gMonthDay hexBinary base64Binary QName'.split(
    ' ',
  );
const BUILTINS = [...Object.keys(INTEGERS), ...OTHERS];
const FIELDS = ['email', 'city', 'firstName', 'description', 'Größe', 'élément', 'zip-code', 'a.b', '_id', 'iban'];
const PATTERNS = [
  ['[A-Z]{3}\\d{4}', 7],
  ['\\d{5}(-\\d{4})?', 5],
  ['[a-z]+@[a-z]+\\.(com|org)', 7],
  ['(red|green)-[0-9]{1,3}', 5],
  ['\\i\\c*', 1],
  ['[^a-z ]{2,}', 2],
  ['a.c', 3],
];

/** The facets of a restriction of `base` that some text satisfies. */
function facets(r, base) {
  const facet = (name, value) => `<xs:${name} value="${value}"/>`;
  if (INTEGERS[base]) {
    const [low, high] = INTEGERS[base];
    const from = low + r.below(Math.min(high - low, 5000));
    const span = 2 + r.below(50);
    return r.pick([
      () => facet('minInclusive', from),
      () => facet('maxInclusive', high - r.below(100)),
      () => facet('minExclusive', from) + facet('maxInclusive', Math.min(from + span, high)),
      () => facet('minInclusive', from) + facet('maxExclusive', Math.min(from + span, high)),
      () => facet('totalDigits', 1 + r.below(4)),
      () => facet('enumeration', from) + facet('enumeration', low),
    ])();
  }
  if (base === 'decimal' || base === 'float' || base === 'double') {
    const from = (r.below(2000) - 1000) / 8;
    const digits = [() => facet('fractionDigits', r.below(3)), () => facet('totalDigits', 1 + r.below(5))];
    return r.pick([
      () => facet('minExclusive', from) + facet('maxExclusive', from + 0.125),
      () => facet('minInclusive', from) + facet('maxInclusive', from),
      () => facet('minInclusive', from) + facet('maxInclusive', from + 3) + (base === 'decimal' ? digits[0]() : ''),
      () => facet('maxExclusive', from),
      () => facet('enumeration', from),
      ...(base === 'decimal' ? digits : []),
    ])();
  }
  if (base === 'hexBinary' || base === 'base64Binary') {
    return r.pick([facet('length', r.below(20)), facet('minLength', r.below(9)), facet('maxLength', r.below(9))]);
  }
  if (base === 'date') return facet('minInclusive', `20${10 + r.below(80)}-02-03`);
  if (base === 'dateTime') return facet('maxInclusive', `20${10 + r.below(80)}-02-03T04:05:06`);
  if (['string', 'normalizedString', 'token'].includes(base)) {
    const [pattern, length] = r.pick(PATTERNS);
    const least = r.below(12);
    return r.pick([
      () => facet('length', r.below(30)),
      () => facet('maxLength', 1 + r.below(60)),
      () => facet('minLength', least) + facet('maxLength', least + r.below(9)),
      () => facet('pattern', pattern),
      () => facet('pattern', pattern) + facet('maxLength', length + r.below(5)),
      () => facet('pattern', pattern) + facet('pattern', '[0-9]{3}'),
      () => facet('enumeration', 'A &amp; B') + facet('enumeration', '{{x}}'),
      () => facet('enumeration', '&lt;tag attribute=&quot;1&quot;&gt;'),
    ])();
  }
  if (['NMTOKEN', 'Name', 'NCName', 'anyURI'].includes(base)) {
    return r.pick([facet('length', 1 + r.below(20)), facet('maxLength', 1 + r.below(9)), facet('enumeration', 'a-b')]);
  }
  return '';
}

class Schema {
  constructor(r, prefix, uri, others) {
    Object.assign(this, { r, prefix, uri, others });
    this.count = 0;
    this.parts = [];
    this.simple = [];
    // Those a required element may have: none holds itself.
    this.complex = [];
    this.extensible = [];
    this.elements = [];
    this.attributes = [];
    this.qualified = r.chance(50);
  }

  name(kind) {
    this.count += 1;
    const field = kind === 'e' && this.r.chance(20) ? this.r.pick(FIELDS) : kind;
    // Ends with a letter: `email` alone gets fake data, the others have a name of their own.
    return `${field}${this.prefix}${this.count}`;
  }

  anySimple() {
    const known = [this, ...this.others].flatMap((s) => s.simple.map((name) => `${s.prefix}:${name}`));
    if (known.length && this.r.chance(50)) return `type="${this.r.pick(known)}"`;
    return `type="xs:${this.r.pick(BUILTINS)}"`;
  }

  /** The type of an attribute: never an ID, which an element may carry only once. */
  attributeType() {
    return this.anySimple().replace('"xs:ID"', '"xs:NCName"');
  }

  makeSimple() {
    const { r } = this;
    const name = this.name('S');
    const base = r.pick(BUILTINS.filter((b) => b !== 'QName' && b !== 'ID'));
    const narrowed = `<xs:restriction base="xs:${base}">${facets(r, base)}</xs:restriction>`;
    const list = r.pick(['int', 'date', 'boolean', 'NMTOKEN', 'decimal']);
    const inside = r.pick([
      narrowed,
      narrowed,
      narrowed,
      `<xs:list itemType="xs:${list}"/>`,
      `<xs:restriction><xs:simpleType><xs:list itemType="xs:${list}"/></xs:simpleType><xs:length value="${1 + r.below(4)}"/></xs:restriction>`,
      `<xs:union memberTypes="xs:${base} xs:boolean"/>`,
      `<xs:union><xs:simpleType>${narrowed}</xs:simpleType></xs:union>`,
    ]);
    this.parts.push(`<xs:simpleType name="${name}">${inside}</xs:simpleType>`);
    this.simple.push(name);
  }

  makeAttributes() {
    const { r } = this;
    const made = Array.from({ length: r.below(3) }, () => {
      const use = r.pick(['', ' use="required"', ' use="optional"']);
      const form = r.pick(['', '', ' form="qualified"', ' form="unqualified"']);
      if (r.chance(15))
        return `<xs:attribute name="${this.name('a')}" type="xs:string" fixed="it&apos;s &quot;1&quot;"/>`;
      return `<xs:attribute name="${this.name('a')}"${use}${form} ${this.attributeType()}/>`;
    });
    if (this.attributes.length && r.chance(30)) {
      made.push(`<xs:attribute ref="${this.prefix}:${this.attributes.pop()}" use="required"/>`);
    }
    if (r.chance(15)) {
      const group = this.name('G');
      this.parts.push(
        `<xs:attributeGroup name="${group}"><xs:attribute name="${this.name('a')}" use="required" ${this.attributeType()}/></xs:attributeGroup>`,
      );
      made.push(`<xs:attributeGroup ref="${this.prefix}:${group}"/>`);
    }
    return made.join('');
  }

  /** An element inside a type. `self`: the type it is in, which only an optional element may have. */
  element(self) {
    const { r } = this;
    const known = [this, ...this.others].flatMap((s) => s.complex.map((name) => `${s.prefix}:${name}`));
    const occurs = r.pick([
      '',
      '',
      ' minOccurs="0"',
      ' minOccurs="2" maxOccurs="3"',
      ' minOccurs="0" maxOccurs="unbounded"',
    ]);
    const form = r.pick(['', '', '', ' form="qualified"', ' form="unqualified"']);
    // Each referred to once: twice in one type, a reader could not always tell which one it reads.
    const roots = [this, ...this.others].filter((s) => s.elements.length);
    if (self && r.chance(12))
      return `<xs:element name="${this.name('e')}" type="${this.prefix}:${self}" minOccurs="0"/>`;
    if (self && r.chance(8))
      return `<xs:element name="${this.name('e')}" type="${this.prefix}:${self}" nillable="true"/>`;
    if (roots.length && r.chance(15)) return `<xs:element ref="${roots[0].prefix}:${roots[0].elements.pop()}"/>`;
    if (known.length && r.chance(35))
      return `<xs:element name="${this.name('e')}"${occurs}${form} type="${r.pick(known)}"/>`;
    if (r.chance(8)) return `<xs:element name="${this.name('e')}" type="xs:string" default="{{fake.City}} &lt;b&gt;"/>`;
    if (r.chance(8))
      return `<xs:element name="${this.name('e')}"${occurs}><xs:complexType>${this.makeAttributes()}</xs:complexType></xs:element>`;
    if (r.chance(5)) return `<xs:element name="${this.name('e')}"/>`;
    return `<xs:element name="${this.name('e')}"${occurs}${form} ${this.anySimple()}/>`;
  }

  content(self, depth = 0) {
    const { r } = this;
    const parts = Array.from({ length: 1 + r.below(4) }, () => {
      if (depth < 2 && r.chance(15)) return this.content(self, depth + 1);
      if (depth < 2 && r.chance(8)) {
        const group = this.name('g');
        this.parts.push(`<xs:group name="${group}">${this.content(undefined, 2)}</xs:group>`);
        return `<xs:group ref="${this.prefix}:${group}"/>`;
      }
      return this.element(self);
    });
    const kind = r.chance(25) ? 'choice' : 'sequence';
    return `<xs:${kind}>${parts.join('')}</xs:${kind}>`;
  }

  makeComplex() {
    const { r } = this;
    const name = this.name('T');
    const open = `<xs:complexType name="${name}">`;
    const end = '</xs:complexType>';
    const own = this.extensible.length ? `${this.prefix}:${r.pick(this.extensible)}` : null;
    const kind = r.below(own ? 8 : 5);
    let made;
    if (kind === 0) {
      const text = `<xs:extension base="xs:${r.pick(['string', 'decimal', 'date'])}">${this.makeAttributes()}</xs:extension>`;
      made = `${open}<xs:simpleContent>${text}</xs:simpleContent>${end}`;
    } else if (kind === 1) {
      const fields = Array.from(
        { length: 1 + r.below(3) },
        () => `<xs:element name="${this.name('e')}" ${this.anySimple()}/>`,
      );
      made = `${open}<xs:all>${fields.join('')}</xs:all>${this.makeAttributes()}${end}`;
    } else if (kind === 2) {
      const any = r.pick([
        '',
        '<xs:any namespace="##other" processContents="lax"/>',
        '<xs:any processContents="skip" minOccurs="0"/>',
      ]);
      made = `${open}<xs:sequence><xs:element name="${this.name('e')}" ${this.anySimple()}/>${any}</xs:sequence>${end}`;
    } else if (kind >= 5) {
      const added = r.chance(80) ? this.content(name) : '';
      made = `${open}<xs:complexContent><xs:extension base="${own}">${added}${this.makeAttributes()}</xs:extension></xs:complexContent>${end}`;
      this.extensible.push(name);
    } else {
      made = `${open.replace('>', r.chance(15) ? ' mixed="false">' : '>')}${this.content(name)}${this.makeAttributes()}${end}`;
      this.extensible.push(name);
    }
    this.parts.push(made);
    this.complex.push(name);
  }

  /** An abstract type and the one made from it, a base with a restriction of it, an element that stands for another. */
  makeSpecial() {
    const { r, prefix } = this;
    const [a, b, c] = [this.name('A'), this.name('B'), this.name('C')];
    const field = `<xs:sequence><xs:element name="${this.name('e')}" ${this.anySimple()}/></xs:sequence>`;
    const extended = `<xs:complexContent><xs:extension base="${prefix}:${a}">${field}</xs:extension></xs:complexContent>`;
    const [first, second] = [this.name('e'), this.name('e')];
    r.pick([
      () => {
        this.parts.push(`<xs:complexType name="${a}" abstract="true">${field}</xs:complexType>`);
        this.parts.push(
          `<xs:complexType name="${b}">${extended.replaceAll(/name="[^"]*"/g, `name="${second}"`)}</xs:complexType>`,
        );
        this.complex.push(a, b);
      },
      () => {
        const kept = `<xs:element name="${first}" type="xs:int"/>`;
        this.parts.push(
          `<xs:complexType name="${a}"><xs:sequence>${kept}<xs:element name="${second}" type="xs:string" minOccurs="0"/></xs:sequence><xs:attribute name="kept" type="xs:int" use="required"/><xs:attribute name="gone" type="xs:int"/></xs:complexType>`,
          `<xs:complexType name="${b}"><xs:complexContent><xs:restriction base="${prefix}:${a}"><xs:sequence>${kept}</xs:sequence><xs:attribute name="gone" use="prohibited"/></xs:restriction></xs:complexContent></xs:complexType>`,
        );
        this.complex.push(a, b);
      },
      () => {
        this.parts.push(
          `<xs:element name="${a}" type="xs:string" abstract="true"/>`,
          `<xs:element name="${b}" substitutionGroup="${prefix}:${a}"/>`,
        );
        this.elements.push(r.pick([a, b]));
      },
      () => {
        this.parts.push(
          `<xs:complexType name="${a}"><xs:simpleContent><xs:extension base="xs:string"><xs:attribute name="unit" type="xs:string" use="required"/></xs:extension></xs:simpleContent></xs:complexType>`,
          `<xs:complexType name="${b}"><xs:simpleContent><xs:restriction base="${prefix}:${a}"><xs:maxLength value="${1 + r.below(9)}"/></xs:restriction></xs:simpleContent></xs:complexType>`,
        );
        this.complex.push(a, b);
      },
      () => {
        this.parts.push(`<xs:attribute name="${c}" ${this.attributeType()}/>`);
        this.attributes.push(c);
      },
    ])();
  }

  fill() {
    const { r } = this;
    for (let n = 2 + r.below(4); n > 0; n--) this.makeSimple();
    for (let n = 2 + r.below(5); n > 0; n--) r.chance(35) ? this.makeSpecial() : this.makeComplex();
    return this;
  }

  text(imports) {
    const known = [this, ...this.others].filter((s) => s.uri).map((s) => `xmlns:${s.prefix}="${s.uri}"`);
    const form = this.qualified ? ' elementFormDefault="qualified"' : '';
    return `<xs:schema ${XS} ${known.join(' ')}${this.uri ? ` targetNamespace="${this.uri}"` : ''}${form}>${imports}${this.parts.join('\n')}</xs:schema>`;
  }
}

/** A WSDL with the files it imports, the schemas a judge needs, and what each of its operations must answer. */
export function makeWsdl(seed) {
  const r = random(seed);
  const common = new Schema(r, 'c', 'urn:example:common', []).fill();
  const main = new Schema(r, 'm', 'http://example.com/main?a=1&amp;b=2', [common]).fill();
  // Drawn apart, so that the rest of the document stays the one its seed always made.
  const faults = random(seed + 1e6);
  const operations = Array.from({ length: 1 + r.below(4) }, (_, n) => ({
    name: `op${n + 1}`,
    rpc: r.chance(25),
    oneWay: r.chance(10),
    header: r.chance(20),
  }));
  const calls = [];
  const messages = [];
  const ports = [];
  const bound = { 11: [], 12: [] };
  for (const { name, rpc, oneWay, header } of operations) {
    main.parts.push(`<xs:element name="${name}"><xs:complexType/></xs:element>`);
    const answers = `${name}Answer`;
    const all = [...main.complex.map((t) => `m:${t}`), ...common.complex.map((t) => `c:${t}`)];
    const type = r.pick(all);
    if (header) main.parts.push(`<xs:element name="${name}Header" ${main.anySimple()}/>`);
    const types = [type, r.pick(BUILTINS.map((t) => `xs:${t}`))];
    if (rpc) {
      const inside = types.map((t, i) => `<xs:element name="part${i}" type="${t}"/>`);
      calls.push(
        `<xs:element name="${name}Response"><xs:complexType><xs:sequence>${inside.join('')}</xs:sequence></xs:complexType></xs:element>`,
      );
    } else {
      main.parts.push(
        r.chance(50)
          ? `<xs:element name="${answers}" type="${type}"/>`
          : `<xs:element name="${answers}"><xs:complexType>${main.content()}</xs:complexType></xs:element>`,
      );
    }
    const parts = rpc
      ? types.map((t, i) => `<w:part name="part${i}" type="${t}"/>`)
      : [`<w:part name="parameters" element="m:${answers}"/>`];
    if (header) parts.push(`<w:part name="header" element="m:${name}Header"/>`);
    if (!oneWay) {
      main.parts.push(`<xs:element name="${name}Fault" type="${faults.pick(all)}"/>`);
      messages.push(`<w:message name="${name}Fault"><w:part name="fault" element="m:${name}Fault"/></w:message>`);
    }
    messages.push(
      `<w:message name="${name}In">${rpc ? '' : `<w:part name="parameters" element="m:${name}"/>`}</w:message>`,
      `<w:message name="${name}Out">${parts.join('')}</w:message>`,
    );
    const output = oneWay
      ? ''
      : `<w:output message="t:${name}Out"/><w:fault name="${name}Fault" message="t:${name}Fault"/>`;
    ports.push(`<w:operation name="${name}"><w:input message="t:${name}In"/>${output}</w:operation>`);
    for (const version of [11, 12]) {
      const body = `<s${version}:body use="literal"${rpc ? ' namespace="urn:example:calls"' : ''}/>`;
      const head = header ? `<s${version}:header message="t:${name}Out" part="header" use="literal"/>` : '';
      bound[version].push(
        `<w:operation name="${name}"><s${version}:operation soapAction="urn:example/${name}" style="${rpc ? 'rpc' : 'document'}"/><w:input>${body}</w:input>${oneWay ? '' : `<w:output>${head}${body}</w:output><w:fault name="${name}Fault"><s${version}:fault name="${name}Fault" use="literal"/></w:fault>`}</w:operation>`,
      );
    }
  }
  const apart = r.chance(50);
  const imports = `<xs:import namespace="${common.uri}"${apart ? ' schemaLocation="types/common.xsd"' : ''}/>`;
  const binding = (version) =>
    `<w:binding name="b${version}" type="t:port"><s${version}:binding transport="http://schemas.xmlsoap.org/soap/http"/>${bound[version].join('')}</w:binding>`;
  const wsdl = `<?xml version="1.0" encoding="UTF-8"?>
<w:definitions xmlns:w="http://schemas.xmlsoap.org/wsdl/" xmlns:s11="http://schemas.xmlsoap.org/wsdl/soap/" xmlns:s12="http://schemas.xmlsoap.org/wsdl/soap12/" ${XS} xmlns:m="${main.uri}" xmlns:c="${common.uri}" xmlns:t="urn:example:service" targetNamespace="urn:example:service">
<w:types>${apart ? '' : common.text('')}${main.text(imports)}</w:types>
${messages.join('\n')}
<w:portType name="port">${ports.join('')}</w:portType>
${binding(11)}
${binding(12)}
<w:service name="Made"><w:port name="p11" binding="t:b11"><s11:address location="http://example.com/made"/></w:port><w:port name="p12" binding="t:b12"><s12:address location="http://example.com/made"/></w:port></w:service>
</w:definitions>`;
  const files = [{ name: 'made.wsdl', text: wsdl }];
  if (apart) files.push({ name: 'common.xsd', text: common.text('') });
  const callsText = `<xs:schema ${XS} xmlns:m="${main.uri}" xmlns:c="${common.uri}" targetNamespace="urn:example:calls"><xs:import namespace="${main.uri}"/><xs:import namespace="${common.uri}"/>${calls.join('')}</xs:schema>`;
  return {
    files,
    operations,
    schemas: [
      { uri: common.uri, text: common.text('') },
      { uri: main.uri, text: main.text(`<xs:import namespace="${common.uri}"/>`) },
      { uri: 'urn:example:calls', text: callsText },
    ],
  };
}
