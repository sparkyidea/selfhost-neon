use serde_json::json;

use crate::common::{
    api, checksum, connect, endpoint_port, exclusive, pg_tool_in_container, restore_in_container, seed, wait_for_export,
};

/// Creates a project on the given major version, exports and restores it, then checks the bundled extensions.
async fn project_works_on(major: u32) {
    let _guard = exclusive().await;
    let api = api().await;

    let organization_id = api.create_organization(&format!("Postgres {major} Org")).await;
    let project_id = api
        .create_project_with_version(&organization_id, &format!("Postgres {major} Project"), &format!("V{major}"))
        .await;

    let source = api.create_branch(&organization_id, &project_id, "production", None).await;
    let source_id = source["id"].as_str().unwrap().to_string();
    let source_endpoint = api.start_endpoint(&organization_id, &project_id, &source_id).await;
    let source_client = connect(&source_endpoint).await;

    let version: String = source_client
        .query_one("SHOW server_version_num", &[])
        .await
        .expect("failed to read the server version")
        .get(0);
    assert_eq!(version.parse::<u32>().unwrap() / 10000, major, "unexpected server version {version}");

    seed(&source_client, 20).await;
    let expected_payload = checksum(&source_client).await;

    let (status, body) = api
        .start_export(&organization_id, &project_id, &source_id, json!({ "format": "custom" }))
        .await;
    assert_eq!(status.as_u16(), 202, "export should be accepted: {body}");
    let (status, _) = wait_for_export(&api, &organization_id, &project_id, &source_id).await;
    assert_eq!(status["state"], "completed", "export should complete: {status}");
    assert!(
        status["pg_dump_version"].as_str().is_some_and(|version| version.starts_with(&format!("{major}."))),
        "the export should use pg_dump {major}: {status}"
    );
    let token = api.new_download_token(&organization_id, &project_id, &source_id).await;
    let dump = api
        .download_export(&organization_id, &project_id, &source_id, Some(&token))
        .await
        .bytes()
        .await
        .expect("failed to read the export");

    let target = api.create_branch(&organization_id, &project_id, "restored", None).await;
    let target_id = target["id"].as_str().unwrap().to_string();
    let target_endpoint = api.start_endpoint(&organization_id, &project_id, &target_id).await;
    restore_in_container(&dump, "custom", &format!("v{major}"), &target_endpoint);
    let target_client = connect(&target_endpoint).await;
    assert_eq!(checksum(&target_client).await, expected_payload, "restored payload must match");

    // pgvector is not a trusted extension, so only the superuser can create it.
    let superuser_url = format!("postgresql://cloud_admin@127.0.0.1:{}/postgres", endpoint_port(&source_endpoint));
    let output = pg_tool_in_container(
        &format!("v{major}"),
        "psql",
        &["-X", "-v", "ON_ERROR_STOP=1", "-d", &superuser_url, "-c", "CREATE EXTENSION vector"],
        &[],
    );
    assert!(output.status.success(), "could not create pgvector:\n{}", String::from_utf8_lossy(&output.stderr));
    source_client
        .batch_execute(
            "CREATE EXTENSION postgis;
             CREATE TABLE items (id int, embedding vector(3));
             INSERT INTO items SELECT n, ARRAY[n, n + 1, n + 2]::vector FROM generate_series(1, 1000) n;
             CREATE INDEX ON items USING hnsw (embedding vector_l2_ops);",
        )
        .await
        .expect("the bundled extensions should work");

    // Restart the endpoint so that the data is read back from the pageserver.
    drop(source_client);
    api.stop_endpoint(&organization_id, &project_id, &source_id).await;
    let source_endpoint = api.start_endpoint(&organization_id, &project_id, &source_id).await;
    let source_client = connect(&source_endpoint).await;
    assert_eq!(checksum(&source_client).await, expected_payload, "data must survive an endpoint restart");
    let nearest: i32 = source_client
        .query_one("SELECT id FROM items ORDER BY embedding <-> '[5,6,7]' LIMIT 1", &[])
        .await
        .expect("the vector index should be readable after a restart")
        .get(0);
    assert_eq!(nearest, 5);

    api.stop_running_endpoints(&organization_id, &project_id).await;
}

#[tokio::test]
async fn postgres_15_project_works() {
    project_works_on(15).await;
}

#[tokio::test]
async fn postgres_16_project_works() {
    project_works_on(16).await;
}

#[tokio::test]
async fn postgres_18_project_works() {
    project_works_on(18).await;
}

#[tokio::test]
async fn postgres_19_project_works() {
    project_works_on(19).await;
}
