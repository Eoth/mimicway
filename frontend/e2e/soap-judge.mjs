// The judge of the envelopes a WSDL becomes: libxml2, compiled for Node (`xmllint-wasm`), validates each whole envelope
// against the schemas of its document. What the envelope itself must be is written here, both versions of SOAP: at most
// one header, then one body, each holding only elements the schemas declare, or a fault in the body, as the envelope
// schema of its version describes it (https://schemas.xmlsoap.org/soap/envelope/, https://www.w3.org/2003/05/soap-envelope/).
//
// What it does not see: libxml2 checks neither that a `QName` names something, nor that an `ID` is unique.
import { validateXML } from 'xmllint-wasm';

const XS = 'http://www.w3.org/2001/XMLSchema';
export const ENVELOPES = {
  11: 'http://schemas.xmlsoap.org/soap/envelope/',
  12: 'http://www.w3.org/2003/05/soap-envelope',
};

const DETAIL =
  '<xs:complexType><xs:sequence><xs:any minOccurs="0" maxOccurs="unbounded" processContents="strict" namespace="##any"/></xs:sequence></xs:complexType>';
const FAULTS = {
  // Its elements are in no namespace.
  11: `<xs:element name="faultcode" type="xs:QName" form="unqualified"/><xs:element name="faultstring" type="xs:string" form="unqualified"/>
<xs:element name="faultactor" type="xs:anyURI" form="unqualified" minOccurs="0"/><xs:element name="detail" form="unqualified" minOccurs="0">${DETAIL}</xs:element>`,
  12: `<xs:element name="Code"><xs:complexType><xs:sequence><xs:element name="Value"><xs:simpleType><xs:restriction base="xs:QName">
<xs:enumeration value="s:Sender"/><xs:enumeration value="s:Receiver"/></xs:restriction></xs:simpleType></xs:element></xs:sequence></xs:complexType></xs:element>
<xs:element name="Reason"><xs:complexType><xs:sequence><xs:element name="Text" maxOccurs="unbounded"><xs:complexType><xs:simpleContent><xs:extension base="xs:string">
<xs:anyAttribute namespace="http://www.w3.org/XML/1998/namespace" processContents="skip"/></xs:extension></xs:simpleContent></xs:complexType></xs:element></xs:sequence></xs:complexType></xs:element>
<xs:element name="Detail" minOccurs="0">${DETAIL}</xs:element>`,
};

const envelope = (
  version,
  uri,
  imports,
) => `<xs:schema xmlns:xs="${XS}" xmlns:s="${uri}" targetNamespace="${uri}" elementFormDefault="qualified">
${imports}
<xs:complexType name="Block"><xs:sequence><xs:any minOccurs="0" maxOccurs="unbounded" processContents="strict" namespace="##other"/></xs:sequence></xs:complexType>
<xs:complexType name="Fault"><xs:sequence>${FAULTS[version]}</xs:sequence></xs:complexType>
<xs:complexType name="Body"><xs:choice><xs:element name="Fault" type="s:Fault"/><xs:group ref="s:Blocks"/></xs:choice></xs:complexType>
<xs:group name="Blocks"><xs:sequence><xs:any minOccurs="0" maxOccurs="unbounded" processContents="strict" namespace="##other"/></xs:sequence></xs:group>
<xs:element name="Envelope"><xs:complexType><xs:sequence>
<xs:element name="Header" type="s:Block" minOccurs="0"/><xs:element name="Body" type="s:Body"/>
</xs:sequence></xs:complexType></xs:element>
</xs:schema>`;

/**
 * Validates envelopes of one version of SOAP against schemas, one per namespace, whose imports of each other may give
 * no address: `[{ uri, text }]`, the `uri` as it is written in XML. Returns what is wrong, one text per error.
 */
export async function envelopeErrors(version, envelopes, schemas) {
  const file = (n) => `schema${n}.xsd`;
  // Each import is given the address of the file here: libxml2 follows no other.
  const located = (text) =>
    text.replaceAll(/<((?:\w+:)?import)\b([^>]*?)(\/?)>/g, (whole, tag, rest, end) => {
      const uri = /namespace=(?:"([^"]*)"|'([^']*)')/.exec(rest);
      const at = schemas.findIndex((schema) => schema.uri === (uri?.[1] ?? uri?.[2]));
      if (at < 0) return whole;
      return `<${tag} namespace="${schemas[at].uri}" schemaLocation="${file(at)}"${end}>`;
    });
  const imports = schemas.map(({ uri }, n) => `<xs:import namespace="${uri}" schemaLocation="${file(n)}"/>`);
  const result = await validateXML({
    xml: envelopes.map((contents, n) => ({ fileName: `envelope${n}.xml`, contents })),
    schema: [{ fileName: 'envelope.xsd', contents: envelope(version, ENVELOPES[version], imports.join('\n')) }],
    preload: schemas.map(({ text }, n) => ({ fileName: file(n), contents: located(text) })),
    maxMemoryPages: 4096,
  });
  return result.valid ? [] : result.errors.map((error) => error.rawMessage);
}
