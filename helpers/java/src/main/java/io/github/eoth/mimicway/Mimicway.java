package io.github.eoth.mimicway;

import java.io.IOException;
import java.io.UncheckedIOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublisher;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse;
import java.net.http.HttpResponse.BodyHandlers;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.Base64;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Mimicway from a Java test: loads mocks, starts again, checks what the application called. It calls the management API
 * and does nothing else, with the JDK alone, from Java 11 on.
 *
 * <pre>{@code
 * Mimicway mimicway = Mimicway.at("http://localhost:7342");
 * mimicway.load(Path.of("mocks.json"));
 * mimicway.reset();
 * // the application makes its calls
 * mimicway.verify(Calls.to("POST", "/payments/payments").withJson("/amount", 42).times(1));
 * }</pre>
 */
public final class Mimicway {
    // An exported file of a rule, by its digest: a quote of a text inside the JSON is escaped, and never matches.
    private static final Pattern EXPORTED_FILE =
            Pattern.compile("\"[0-9a-f]{64}\"\\s*+:\\s*+\"([A-Za-z0-9+/=]*+)\"");
    private static final Pattern MESSAGE = Pattern.compile("\"message\":\"((?:[^\"\\\\]|\\\\.)*+)\"");
    private static final Pattern ESCAPED = Pattern.compile("\\\\(?:u([0-9a-fA-F]{4})|(.))");
    private static final Duration TIMEOUT = Duration.ofSeconds(30);

    private final HttpClient http = HttpClient.newBuilder().connectTimeout(TIMEOUT).build();
    private final String url;
    private final String token;

    private Mimicway(String url, String token) {
        this.url = url.replaceAll("/+$", "");
        this.token = token;
    }

    /** The instance at this address, such as {@code http://localhost:7342}. */
    public static Mimicway at(String url) {
        return new Mimicway(url, null);
    }

    /** The same instance, called with an API token: for one with authentication. */
    public Mimicway withToken(String apiToken) {
        return new Mimicway(url, apiToken);
    }

    public String url() {
        return url;
    }

    /** Replaces the services and the groups by those of an exported file, as "Import" does, and starts again. */
    public void load(Path file) {
        String exported;
        try {
            exported = Files.readString(file);
        } catch (IOException e) {
            throw new UncheckedIOException("Cannot read " + file, e);
        }
        Matcher files = EXPORTED_FILE.matcher(exported);
        while (files.find()) {
            byte[] bytes = Base64.getDecoder().decode(files.group(1));
            call("POST", "/api/files", "application/octet-stream", BodyPublishers.ofByteArray(bytes));
        }
        json("PUT", "/api/config", exported);
        reset();
    }

    /** Puts the services back as before their first call: the calls received, the states, the collections... */
    public void reset() {
        call("POST", "/api/runtime/reset", null, BodyPublishers.noBody());
    }

    /** Fails with what was called instead, unless the calls received are those expected. */
    public void verify(Calls expected) {
        verify(expected.toString());
    }

    /** The same, with the JSON of {@code POST /api/verify}. */
    public void verify(String expected) {
        String verdict = json("POST", "/api/verify", expected);
        if (!verdict.contains("\"verified\":true")) {
            Matcher message = MESSAGE.matcher(verdict);
            throw new AssertionError(message.find() ? unescape(message.group(1)) : verdict);
        }
    }

    private String json(String method, String path, String json) {
        return call(method, path, "application/json", BodyPublishers.ofString(json));
    }

    private String call(String method, String path, String type, BodyPublisher body) {
        HttpRequest.Builder request =
                HttpRequest.newBuilder(URI.create(url + path)).timeout(TIMEOUT).method(method, body);
        if (type != null) {
            request.header("Content-Type", type);
        }
        if (token != null) {
            request.header("Authorization", "Bearer " + token);
        }
        String called = method + " " + url + path;
        HttpResponse<String> answer;
        try {
            answer = http.send(request.build(), BodyHandlers.ofString());
        } catch (IOException e) {
            throw new UncheckedIOException(called + " failed: is Mimicway there?", e);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new IllegalStateException(called + " was interrupted", e);
        }
        if (answer.statusCode() / 100 != 2) {
            throw new IllegalStateException(called + " answered " + answer.statusCode() + ": " + answer.body());
        }
        return answer.body();
    }

    private static String unescape(String json) {
        return ESCAPED.matcher(json).replaceAll(escape -> {
            String code = escape.group(1);
            String one = code != null
                    ? String.valueOf((char) Integer.parseInt(code, 16))
                    : escape.group(2).replace('n', '\n').replace('t', '\t').replace('r', '\r');
            return Matcher.quoteReplacement(one);
        });
    }
}
