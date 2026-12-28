package io.github.eoth.mimicway;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.net.URI;
import java.net.URLEncoder;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse.BodyHandlers;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.extension.RegisterExtension;
import org.junit.jupiter.api.io.TempDir;

/** Against a real instance: the one at {@code mimicway.url}, or one of its own when {@code mimicway.image} is given. */
class MimicwayTest {
    private static final String IMAGE = System.getProperty("mimicway.image");
    private static final String URL = System.getProperty("mimicway.url", "http://localhost:7342");
    /** What a text must survive: JSON, regular expressions, control characters, other scripts. */
    private static final String HARD = "a\"b\\c\n\t\u0001 \\\" $1 é 漢 \uD83D\uDE00 </x>";

    private static final Path SHOP = Path.of("../helpers/java/src/test/resources/shop.json");

    @RegisterExtension
    static final MimicwayExtension mimicway = MimicwayExtension.with(MimicwayTest::start).loading(SHOP);

    private final HttpClient http = HttpClient.newHttpClient();

    // Closed with the JVM, by Testcontainers.
    @SuppressWarnings("resource")
    private static Mimicway start() {
        return IMAGE == null ? Mimicway.at(URL + "/") : new MimicwayContainer(IMAGE).started();
    }

    private byte[] call(String method, String path, String body, String... headers) throws Exception {
        var request = HttpRequest.newBuilder(URI.create(mimicway.url() + path))
                .method(method, BodyPublishers.ofString(body));
        if (headers.length > 0) {
            request.headers(headers);
        }
        return http.send(request.build(), BodyHandlers.ofByteArray()).body();
    }

    private static String failure(Calls expected) {
        return assertThrows(AssertionError.class, () -> mimicway.verify(expected)).getMessage();
    }

    @Test
    void theServicesTheirFilesAndTheirLongNumbersAreLoaded() throws Exception {
        assertArrayEquals(new byte[] {'%', 'P', 'D', 'F', 0, (byte) 0xff}, call("GET", "/shop/invoice", ""));
        String item = new String(call("GET", "/shop/items/1", ""), StandardCharsets.UTF_8);
        assertTrue(item.contains("9007199254740993"), item);
    }

    @Test
    void theCallsOfATestAreItsOwn() throws Exception {
        call("GET", "/shop/items/1", "");
        mimicway.verify(Calls.to("GET", "/shop/items/{id}").times(1));
        mimicway.client().reset();
        mimicway.verify(Calls.to("GET", "/shop/items/{id}").never());
    }

    @Test
    void loadingTheSameFileAgainStartsAgain() throws Exception {
        call("DELETE", "/shop/items/1", "");
        mimicway.client().load(SHOP);
        mimicway.verify(Calls.to("DELETE", "/shop/*").never());
        assertTrue(new String(call("GET", "/shop/items/1", ""), StandardCharsets.UTF_8).contains("\"id\""));
    }

    @Test
    void eachPartOfACallIsReadAsItWasSent() throws Exception {
        String json = Calls.to("POST", HARD).toString();
        json = json.substring(json.indexOf("\"path\":") + 7, json.indexOf(",\"conditions\""));
        String form = URLEncoder.encode(HARD, StandardCharsets.UTF_8);
        call("POST", "/shop/json", "{\"a\": {\"b\": " + json + "}, \"n\": 42, \"yes\": true}");
        call("POST", "/shop/form?q=" + form, "f=" + form, "X-Run", "seven \"7\"",
                "Content-Type", "application/x-www-form-urlencoded");
        call("POST", "/shop/xml", "<s:order xmlns:s='urn:x'><s:id>42</s:id></s:order>");

        mimicway.verify(Calls.to("POST", "/shop/json").withJson("/a/b", HARD).withJson("/n", 42).withJson("/yes", true));
        mimicway.verify(Calls.to("POST", "/shop/form").withQuery("q", HARD).withFormField("f", HARD)
                .withHeader("X-Run", "seven \"7\"").times(1));
        mimicway.verify(Calls.to("POST", "/shop/xml").withXml("order/id", 42).atLeast(1).atMost(1));
        mimicway.verify(Calls.to("POST", "/shop/json").withJson("/n", 42).withJson("/yes", false).never());
        mimicway.client().verify("{\"service\": \"shop\", \"count\": 3}");
    }

    @Test
    void aFailureSaysWhatWasCalledInstead() throws Exception {
        call("GET", "/shop/items/%22%5C%C3%A9", "");
        assertEquals("Calls expected: exactly 2; found: 0. Nearest calls: GET /shop/items/%22%5C%C3%A9 (404).",
                failure(Calls.to("POST", "/shop/items/{id}").times(2)));
        assertEquals("Calls expected: exactly 0; found: 1.",
                failure(Calls.to("GET", "/shop/items/{id}").never()));
    }

    @Test
    void aCheckThatMeansNothingIsNotASuccessNorAFailureOfTheApplication() {
        var wrong = Calls.to("GET", "/shpo/items/{id}").never();
        String said = assertThrows(IllegalStateException.class, () -> mimicway.verify(wrong)).getMessage();
        assertTrue(said.contains("/api/verify answered 400") && said.contains("/shpo/items"), said);
    }

    @Test
    void anInstanceThatIsNotThereIsSaid() {
        var nobody = Mimicway.at("http://127.0.0.1:1");
        String said = assertThrows(RuntimeException.class, nobody::reset).getMessage();
        assertTrue(said.contains("POST http://127.0.0.1:1/api/runtime/reset"), said);
    }

    @Test
    void aFileThatIsNotAConfigurationIsRefused(@TempDir Path dir) throws Exception {
        Path file = Files.writeString(dir.resolve("mocks.json"), "{\"services\": 1}");
        assertThrows(IllegalStateException.class, () -> mimicway.client().load(file));
        assertDoesNotThrow(() -> mimicway.client().reset());
    }

    @BeforeEach
    void eachTestStartsWithoutACall() {
        mimicway.client().verify("{\"count\": 0}");
    }
}
