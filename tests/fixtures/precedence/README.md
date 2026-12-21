This synthetic project is copied into a fresh directory for each integration test;
`project.env` becomes `.env`. All `marker-do-not-print` values are invented.
The image is intentionally not routable. Tests ask Docker Compose to render its
configuration; they never build an image, contact a registry, or start a container.
