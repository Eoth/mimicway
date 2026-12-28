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
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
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
    // What an exported file of a rule looks like, by its digest: a quote of a text inside the JSON is escaped, and never matches.
    private static final Pattern EXPORTED_FILE = Pattern.compile(
            "\"([0-9a-f]{64})\"\\s*+:\\s*+\"([A-Za-z0-9+/]*+={0,2})\"");
    private static final Pattern MESSAGE = Pattern.compile("\"message\":\"((?:[^\"\\\\]|\\\\.)*+)\"");
    private static final Pattern ESCAPED = Pattern.compile("\\\\(?:u([0-9a-fA-F]{4})|(.))");
    private static final Pattern RESET = Pattern.compile("\"reset\":([0-9]+)");
    private static final Duration TIMEOUT = Duration.ofSeconds(30);

    private final HttpClient http = HttpClient.newBuilder().connectTimeout(TIMEOUT).build();
    private final String url;
    private final String token;
    private volatile String reset;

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
        String stripped = apiToken.strip();
        // Said here: the error of the HTTP client would show the token.
        if (!stripped.matches("[\\x21-\\x7e]+")) {
            throw new IllegalArgumentException("This is not an API token.");
        }
        return new Mimicway(url, stripped);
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
        // Sent as it is written, without the bytes of its files, each of which goes alone.
        String config = EXPORTED_FILE.matcher(exported).replaceAll(found -> {
            byte[] bytes = bytesOf(found.group(1), found.group(2));
            if (bytes == null) {
                return Matcher.quoteReplacement(found.group());
            }
            call("POST", "/api/files", "application/octet-stream", BodyPublishers.ofByteArray(bytes));
            return "\"" + found.group(1) + "\":\"\"";
        });
        json("PUT", "/api/config", config);
        reset();
    }

    /** Puts the services back as before their first call: the calls received, the states, the collections... */
    public void reset() {
        Matcher answer = RESET.matcher(call("POST", "/api/runtime/reset", null, BodyPublishers.noBody()));
        if (!answer.find()) {
            throw new IllegalStateException("This Mimicway is older than this client: it does not count its resets.");
        }
        reset = answer.group(1);
    }

    /**
     * Fails with what was called instead, unless the calls received are those expected.
     *
     * @throws IllegalStateException when the check means nothing, for example because another test has started Mimicway
     *         again since this one did
     */
    public void verify(Calls expected) {
        String check = expected.toString();
        String since = reset == null ? "" : "\"reset\":" + reset + ",";
        verify("{" + since + check.substring(1));
    }

    /** The same, with the JSON of {@code POST /api/verify}. */
    public void verify(String expected) {
        String verdict = json("POST", "/api/verify", expected);
        if (!verdict.contains("\"verified\":true")) {
            Matcher message = MESSAGE.matcher(verdict);
            throw new AssertionError(message.find() ? unescape(message.group(1)) : verdict);
        }
    }

    /** The bytes, or null when they are not those of this digest: a text of the mocks that looks like a file. */
    private static byte[] bytesOf(String digest, String base64) {
        try {
            byte[] bytes = Base64.getDecoder().decode(base64);
            StringBuilder found = new StringBuilder();
            for (byte one : MessageDigest.getInstance("SHA-256").digest(bytes)) {
                found.append(String.format("%02x", one));
            }
            return found.toString().equals(digest) ? bytes : null;
        } catch (IllegalArgumentException e) {
            return null;
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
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
