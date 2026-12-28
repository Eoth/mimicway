package io.github.eoth.mimicway;

import java.util.ArrayList;
import java.util.List;

/** The calls a test expects, and how many: at least one, unless a number is given. */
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
        return new Calls(method, path, List.of(), "");
    }

    /** The value at a JSON pointer of the body, such as {@code /order/id}. */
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
