package io.github.eoth.mimicway;

import org.testcontainers.containers.GenericContainer;
import org.testcontainers.containers.wait.strategy.Wait;
import org.testcontainers.utility.DockerImageName;

/**
 * An instance of its own for a test class, started by Testcontainers. Name the version of the image: the tests of today
 * then run the same tomorrow.
 *
 * <pre>{@code
 * static final MimicwayContainer container = new MimicwayContainer("ghcr.io/eoth/mimicway:<version>");
 *
 * @RegisterExtension
 * static final MimicwayExtension mimicway =
 *         MimicwayExtension.with(container::started).loading(Path.of("mocks.json"));
 * }</pre>
 */
public class MimicwayContainer extends GenericContainer<MimicwayContainer> {
    private static final int PORT = 7342;

    public MimicwayContainer(String image) {
        super(DockerImageName.parse(image));
        withExposedPorts(PORT);
        waitingFor(Wait.forHttp("/api/health").forPort(PORT));
    }

    /** Starts the instance if it is not yet, and gives its client. */
    public Mimicway started() {
        start();
        return client();
    }

    public Mimicway client() {
        return Mimicway.at(url());
    }

    /** The address of the instance for what runs outside the containers. */
    public String url() {
        return "http://" + getHost() + ":" + getMappedPort(PORT);
    }
}
