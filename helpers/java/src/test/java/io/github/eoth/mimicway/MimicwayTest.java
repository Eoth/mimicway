package io.github.eoth.mimicway;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.sun.net.httpserver.HttpServer;
import java.math.BigDecimal;
import java.net.InetSocketAddress;
import java.net.URI;
import java.net.URLEncoder;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse.BodyHandlers;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.Base64;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Random;
import java.util.concurrent.CopyOnWriteArrayList;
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
    void whatATestNeverSetIsRefusedNotLookedFor() {
        Calls pay = Calls.to("POST", "/shop/json");
        Object[] wrong = {null, List.of(1, 2), Map.of("a", 1), new int[] {1}, Optional.of(1), new Object()};
        for (Object value : wrong) {
            assertThrows(IllegalArgumentException.class, () -> pay.withJson("/id", value));
            assertThrows(IllegalArgumentException.class, () -> pay.withHeader("X-Id", value));
        }
        assertThrows(NullPointerException.class, () -> pay.withJson(null, 1));
        assertThrows(NullPointerException.class, () -> Calls.to(null, "/shop/json"));
        assertThrows(NullPointerException.class, () -> Calls.to("POST", null));
        assertThrows(IllegalStateException.class, () -> mimicway.verify(pay.times(-1)));
    }

    @Test
    void aNumberIsComparedByItsValue() throws Exception {
        call("POST", "/shop/json", "{\"a\": 42.50, \"b\": 100, \"c\": 10000000}");
        Calls pay = Calls.to("POST", "/shop/json");
        mimicway.verify(pay.withJson("/a", new BigDecimal("42.5")).withJson("/b", 100.0).withJson("/c", 1e7).times(1));
        assertEquals("Calls expected: exactly 0; found: 1.",
                failure(pay.withJson("/a", new BigDecimal("42.500")).never()));
        mimicway.verify(pay.withJson("/a", 42.51).never());
    }

    @Test
    void aCheckAfterSomebodyElseStartedAgainIsRefused() throws Exception {
        call("DELETE", "/shop/items/1", "");
        Mimicway.at(mimicway.url()).reset();
        var deleted = Calls.to("DELETE", "/shop/items/1").never();
        String said = assertThrows(IllegalStateException.class, () -> mimicway.verify(deleted)).getMessage();
        assertTrue(said.contains("answered 409") && said.contains("started again"), said);
    }

    @Test
    void filesLargerThanARequestOfTheManagementApiAreLoaded(@TempDir Path dir) throws Exception {
        byte[] bytes = new byte[3_000_000];
        new Random(7).nextBytes(bytes);
        StringBuilder digest = new StringBuilder();
        for (byte one : MessageDigest.getInstance("SHA-256").digest(bytes)) {
            digest.append(String.format("%02x", one));
        }
        String notAFile = "a".repeat(64);
        String mocks = "{\"groups\": [], \"services\": [{\"name\": \"large\", \"listen_path\": \"\", \"real_target_url\": \"\","
                + "\"is_mocked\": true, \"wsdl_mode\": \"auto\", \"collections\": [{\"path\": \"/keys/{id}\", \"items\":"
                + "[{\"id\": \"1\", \"" + notAFile + "\": \"a\"}]}], \"rules\": [{\"name\": \"file\", \"method\": \"GET\","
                + "\"sub_path\": \"/file\", \"action\": \"mock\", \"conditions\": {}, \"response\": {\"status\": 200, \"body\": [],"
                + "\"file\": {\"sha256\": \"" + digest + "\", \"name\": \"file\"}}}]}], \"files\": {\"" + digest + "\": \""
                + Base64.getEncoder().encodeToString(bytes) + "\"}}";
        try {
            mimicway.client().load(Files.writeString(dir.resolve("mocks.json"), mocks));
            assertArrayEquals(bytes, call("GET", "/large/file", ""));
            String kept = new String(call("GET", "/large/keys/1", ""), StandardCharsets.UTF_8);
            assertTrue(kept.contains(notAFile + "\":\"a\""), kept);
        } finally {
            mimicway.client().load(SHOP);
        }
    }

    @Test
    void theTokenGoesWithEveryCallAndInNoMessage() throws Exception {
        List<String> seen = new CopyOnWriteArrayList<>();
        var server = HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        server.createContext("/", exchange -> {
            seen.add(exchange.getRequestURI() + " " + exchange.getRequestHeaders().getFirst("Authorization"));
            byte[] answer = "{\"reset\":7,\"verified\":true}".getBytes(StandardCharsets.UTF_8);
            exchange.sendResponseHeaders(200, answer.length);
            exchange.getResponseBody().write(answer);
            exchange.close();
        });
        server.start();
        try {
            var known = Mimicway.at("http://127.0.0.1:" + server.getAddress().getPort()).withToken("mw_secret\n");
            known.reset();
            known.verify(Calls.to("GET", "/"));
        } finally {
            server.stop(0);
        }
        assertEquals(List.of("/api/runtime/reset Bearer mw_secret", "/api/verify Bearer mw_secret"), seen);
        for (String token : List.of("mw_se\ncret", "", "mw_s\u00e9cret")) {
            String said = assertThrows(IllegalArgumentException.class, () -> Mimicway.at("http://a").withToken(token))
                    .getMessage();
            assertFalse(said.contains("cret"), said);
        }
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
