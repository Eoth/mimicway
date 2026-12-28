package io.github.eoth.mimicway;

import java.time.temporal.TemporalAccessor;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.UUID;

/**
 * The calls a test expects, and how many: at least one, unless a number is given.
 *
 * <p>A value is a text, a number, a boolean, an enum, a UUID or a date. Any other is refused, {@code null} first: it is
 * what a variable of the test holds before it is set, and looking for it would make "never called" true.
 */
public final class Calls {
    private final String method;
    private final String path;
    private final List<String> conditions;
    private final String numbers;

    private Calls(String method, String path, List<String> conditions, String numbers) {
        this.method = method;
        this.path = path;
        this.conditions = conditions;
        this.numbers = numbers;
    }

    /**
     * The calls of this method and path: the path as the application calls it, the name of the service included, with
     * {@code {id}} standing for one segment and {@code *} for all the rest.
     */
    public static Calls to(String method, String path) {
        Objects.requireNonNull(method, "A method is expected, not null.");
        Objects.requireNonNull(path, "A path is expected, not null.");
        return new Calls(method, path, List.of(), "");
    }

    /**
     * The value at a JSON pointer of the body, such as {@code /order/id}; a number is compared by its value, not its
     * writing.
     */
    public Calls withJson(String pointer, Object value) {
        return where("JsonPointer", pointer, value);
    }

    /** The text of an element of an XML body, such as {@code Envelope/Body/id}. */
    public Calls withXml(String elements, Object value) {
        return where("XPath", elements, value);
    }

    public Calls withFormField(String name, Object value) {
        return where("FormField", name, value);
    }

    public Calls withHeader(String name, Object value) {
        return where("Header", name, value);
    }

    public Calls withQuery(String name, Object value) {
        return where("QueryParam", name, value);
    }

    public Calls times(int count) {
        return numbered("\"count\":" + count);
    }

    public Calls never() {
        return times(0);
    }

    public Calls atLeast(int count) {
        return numbered("\"at_least\":" + count);
    }

    public Calls atMost(int count) {
        return numbered("\"at_most\":" + count);
    }

    /** The JSON of {@code POST /api/verify}. */
    @Override
    public String toString() {
        return "{\"method\":" + quoted(method) + ",\"path\":" + quoted(path)
                + ",\"conditions\":{\"all_of\":[" + String.join(",", conditions) + "]}" + numbers + "}";
    }

    private Calls numbered(String number) {
        return new Calls(method, path, conditions, numbers + "," + number);
    }

    private Calls where(String source, String key, Object value) {
        Objects.requireNonNull(key, "The name of what is read is expected, not null.");
        boolean written = value instanceof CharSequence || value instanceof Number || value instanceof Boolean
                || value instanceof Character || value instanceof Enum || value instanceof UUID
                || value instanceof TemporalAccessor;
        if (!written) {
            throw new IllegalArgumentException("The value of " + key + " is a text, a number or a boolean, not "
                    + (value == null ? "null" : "a " + value.getClass().getName()) + ".");
        }
        List<String> all = new ArrayList<>(conditions);
        all.add("{\"source\":{\"type\":\"" + source + "\",\"key\":" + quoted(key)
                + "},\"operator\":{\"type\":\"Eq\",\"value\":" + quoted(String.valueOf(value)) + "}}");
        return new Calls(method, path, all, numbers);
    }

    private static String quoted(String text) {
        StringBuilder json = new StringBuilder("\"");
        for (char c : text.toCharArray()) {
            if (c == '"' || c == '\\') {
                json.append('\\').append(c);
            } else if (c < ' ') {
                json.append(String.format("\\u%04x", (int) c));
            } else {
                json.append(c);
            }
        }
        return json.append('"').toString();
    }
}
