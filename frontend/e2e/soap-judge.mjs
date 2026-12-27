// The judge of the envelopes a WSDL becomes: libxml2, compiled for Node (`xmllint-wasm`), validates each whole envelope
// against the schemas of its document. What the envelope itself must be is written here, both versions of SOAP: at most
// one header, then one body, each holding only elements the schemas declare.
//
// What it does not see: libxml2 checks neither that a `QName` names something, nor that an `ID` is unique.
import { validateXML } from 'xmllint-wasm';

const XS = 'http://www.w3.org/2001/XMLSchema';
export const ENVELOPES = {
  11: 'http://schemas.xmlsoap.org/soap/envelope/',
  12: 'http://www.w3.org/2003/05/soap-envelope',
};

const envelope = (
  uri,
  imports,
) => `<xs:schema xmlns:xs="${XS}" xmlns:s="${uri}" targetNamespace="${uri}" elementFormDefault="qualified">
${imports}
<xs:complexType name="Block"><xs:sequence><xs:any minOccurs="0" maxOccurs="unbounded" processContents="strict" namespace="##other"/></xs:sequence></xs:complexType>
<xs:element name="Envelope"><xs:complexType><xs:sequence>
<xs:element name="Header" type="s:Block" minOccurs="0"/><xs:element name="Body" type="s:Block"/>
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
    schema: [{ fileName: 'envelope.xsd', contents: envelope(ENVELOPES[version], imports.join('\n')) }],
    preload: schemas.map(({ text }, n) => ({ fileName: file(n), contents: located(text) })),
    maxMemoryPages: 4096,
  });
  return result.valid ? [] : result.errors.map((error) => error.rawMessage);
}
