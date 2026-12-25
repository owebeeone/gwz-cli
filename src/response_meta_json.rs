pub(crate) fn response_meta_json(meta: &gwz_core::ResponseMeta) -> serde_json::Value {
    let mut value = serde_json::json!({
        "request_id": meta.request_id,
        "schema_version": meta.schema_version,
        "action": format!("{:?}", meta.action),
        "aggregate_status": format!("{:?}", meta.aggregate_status),
        "operation_id": meta.operation_id,
        "message": meta.message,
    });
    if let Some(rows) = &meta.transport {
        value["transport"] = rows.iter().map(transport_observation_json).collect();
    }
    value
}

pub(crate) fn transport_observation_json(
    row: &gwz_core::TransportObservation,
) -> serde_json::Value {
    let method = match row.credential_method {
        gwz_core::TransportCredentialMethod::Unknown => "unknown",
        gwz_core::TransportCredentialMethod::File => "file",
        gwz_core::TransportCredentialMethod::Agent => "agent",
        gwz_core::TransportCredentialMethod::Helper => "helper",
    };
    let source = match row.selection_source {
        gwz_core::TransportSelectionSource::Ambient => "ambient",
        gwz_core::TransportSelectionSource::InvocationRemote => "invocation_remote",
        gwz_core::TransportSelectionSource::InvocationDefault => "invocation_default",
        gwz_core::TransportSelectionSource::LocalConfiguration => "local_configuration",
    };
    let operation = match row.operation {
        gwz_core::TransportOperation::Clone => "clone",
        gwz_core::TransportOperation::Fetch => "fetch",
        gwz_core::TransportOperation::Push => "push",
        gwz_core::TransportOperation::ReadAdvertisement => "read_advertisement",
    };
    let mut value = serde_json::json!({
        "repository_path": row.repository_path, "remote": row.remote, "operation": operation,
        "credential_method": method, "selection_source": source,
        "credential_offered": row.credential_offered, "authenticated": row.authenticated,
        "public_key_fingerprint": row.public_key_fingerprint,
    });
    if let Some(connection) = &row.connection {
        value["connection"] = serde_json::json!({
            "reused": connection.reused, "attempts": connection.attempts,
            "waiting_ms": connection.waiting_ms, "connecting_ms": connection.connecting_ms,
            "signing_in_ms": connection.signing_in_ms,
            "transferring_ms": connection.transferring_ms,
        });
    }
    value
}

/// Leaves out what only `--verbose` shows in the output for machines.
pub(crate) fn drop_connections(meta: &mut gwz_core::ResponseMeta) {
    for row in meta.transport.iter_mut().flatten() {
        row.connection = None;
    }
}

/// One line for each remote of a repository, whatever the number of calls.
pub(crate) fn transport_human_lines(rows: &[gwz_core::TransportObservation]) -> Vec<String> {
    let mut remotes: Vec<Vec<&gwz_core::TransportObservation>> = Vec::new();
    for row in rows {
        let same = |calls: &&mut Vec<&gwz_core::TransportObservation>| {
            calls[0].repository_path == row.repository_path && calls[0].remote == row.remote
        };
        match remotes.iter_mut().find(same) {
            Some(calls) => calls.push(row),
            None => remotes.push(vec![row]),
        }
    }
    remotes
        .iter()
        .filter_map(|calls| remote_human_line(calls))
        .collect()
}

/// `None` if nothing is known about the calls but that they were made.
fn remote_human_line(calls: &[&gwz_core::TransportObservation]) -> Option<String> {
    // The last that signed in, or tried to.
    let row = calls
        .iter()
        .rfind(|row| row.credential_offered)
        .or(calls.last())?;
    let known = row.credential_method != gwz_core::TransportCredentialMethod::Unknown;
    let connections: Vec<_> = calls
        .iter()
        .filter_map(|row| row.connection.as_ref())
        .collect();
    if !known && !row.credential_offered && connections.is_empty() {
        return None;
    }
    let value = transport_observation_json(row);
    let authenticated = match row.authenticated {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    };
    let mut line = format!(
        "{} {}: credential={} source={} offered={} authenticated={}",
        row.repository_path,
        row.remote,
        value["credential_method"].as_str().unwrap(),
        value["selection_source"].as_str().unwrap(),
        row.credential_offered,
        authenticated
    );
    if let Some(fingerprint) = &row.public_key_fingerprint {
        line.push_str(&format!(" fingerprint={fingerprint}"));
    }
    if !connections.is_empty() {
        let reused = connections.iter().filter(|it| it.reused).count();
        let sum = |time: fn(&gwz_core::TransportConnection) -> i64| -> i64 {
            connections.iter().map(|it| time(it)).sum()
        };
        line.push_str(&format!(
            " calls={} opened={} reused={reused} attempts={} waiting={}ms connecting={}ms \
             signing_in={}ms transferring={}ms",
            connections.len(),
            connections.len() - reused,
            sum(|it| it.attempts),
            sum(|it| it.waiting_ms),
            sum(|it| it.connecting_ms),
            sum(|it| it.signing_in_ms),
            sum(|it| it.transferring_ms),
        ));
    }
    Some(line)
}
