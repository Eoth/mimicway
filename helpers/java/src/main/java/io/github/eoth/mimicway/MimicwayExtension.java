package io.github.eoth.mimicway;

import java.nio.file.Path;
import java.util.function.Supplier;
import org.junit.jupiter.api.extension.BeforeAllCallback;
import org.junit.jupiter.api.extension.BeforeEachCallback;
import org.junit.jupiter.api.extension.ExtensionContext;

/**
 * Mimicway in a JUnit 5 test class: loads the mocks once, and starts again before each test.
 *
 * <pre>{@code
 * @RegisterExtension
 * static final MimicwayExtension mimicway =
 *         MimicwayExtension.at("http://localhost:7342").loading(Path.of("mocks.json"));
 * }</pre>
 *
 * Starting again is for everyone who uses the instance: test classes that run at the same time need one each, or a
 * check is refused.
 */
public final class MimicwayExtension implements BeforeAllCallback, BeforeEachCallback {
    private final Supplier<Mimicway> starting;
    private final Path mocks;
    private Mimicway client;

    private MimicwayExtension(Supplier<Mimicway> starting, Path mocks) {
        this.starting = starting;
        this.mocks = mocks;
    }

    /** An instance that is already running. */
    public static MimicwayExtension at(String url) {
        return with(() -> Mimicway.at(url));
    }

    /** An instance that the supplier starts, before the first test: a container, for example. */
    public static MimicwayExtension with(Supplier<Mimicway> starting) {
        return new MimicwayExtension(starting, null);
    }

    /** Loads an exported file before the first test, in place of what the instance holds. */
    public MimicwayExtension loading(Path file) {
        return new MimicwayExtension(starting, file);
    }

    @Override
    public void beforeAll(ExtensionContext context) {
        client();
    }

    @Override
    public void beforeEach(ExtensionContext context) {
        client().reset();
    }

    public synchronized Mimicway client() {
        if (client == null) {
            Mimicway started = starting.get();
            if (mocks != null) {
                started.load(mocks);
            }
            client = started;
        }
        return client;
    }

    public String url() {
        return client().url();
    }

    /** See {@link Mimicway#verify(Calls)}. */
    public void verify(Calls expected) {
        client().verify(expected);
    }
}
