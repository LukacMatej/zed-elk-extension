/// A small built-in catalog of common Elasticsearch / Kibana endpoints.
/// This drives completion suggestions and hover docs. Extend freely —
/// this is intentionally not exhaustive; the goal is a useful starting
/// set covering cluster/index management, search, and Kibana saved objects.
pub struct EndpointDoc {
    pub method: &'static str,
    pub path: &'static str,
    pub summary: &'static str,
}

pub const HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "HEAD"];

pub const ENDPOINTS: &[EndpointDoc] = &[
    EndpointDoc { method: "GET", path: "/_cluster/health", summary: "Cluster health: status (green/yellow/red), node and shard counts." },
    EndpointDoc { method: "GET", path: "/_cluster/state", summary: "Full internal cluster state (large output)." },
    EndpointDoc { method: "GET", path: "/_cluster/stats", summary: "Cluster-wide statistics: indices, docs, store size, JVM, etc." },
    EndpointDoc { method: "GET", path: "/_cat/indices?format=json", summary: "List all indices with health, doc count, and size." },
    EndpointDoc { method: "GET", path: "/_cat/nodes?format=json", summary: "List nodes with role, load, and heap usage." },
    EndpointDoc { method: "GET", path: "/_cat/shards?format=json", summary: "List shard allocation across nodes." },
    EndpointDoc { method: "GET", path: "/{index}/_mapping", summary: "Field mappings (schema) for an index." },
    EndpointDoc { method: "GET", path: "/{index}/_settings", summary: "Index-level settings (shards, replicas, analysis, etc.)." },
    EndpointDoc { method: "GET", path: "/{index}/_count", summary: "Document count for an index, optionally filtered by query." },
    EndpointDoc { method: "POST", path: "/{index}/_search", summary: "Run a Query DSL search against an index or index pattern." },
    EndpointDoc { method: "POST", path: "/{index}/_doc", summary: "Index (create) a new document." },
    EndpointDoc { method: "PUT", path: "/{index}/_doc/{id}", summary: "Index a document with an explicit ID (creates or replaces)." },
    EndpointDoc { method: "DELETE", path: "/{index}/_doc/{id}", summary: "Delete a document by ID." },
    EndpointDoc { method: "POST", path: "/{index}/_update/{id}", summary: "Partially update a document." },
    EndpointDoc { method: "POST", path: "/_bulk", summary: "Bulk index/update/delete operations in one request." },
    EndpointDoc { method: "PUT", path: "/{index}", summary: "Create a new index, optionally with settings/mappings in the body." },
    EndpointDoc { method: "DELETE", path: "/{index}", summary: "Delete an index. Irreversible." },
    EndpointDoc { method: "GET", path: "/_ilm/policy", summary: "List Index Lifecycle Management policies." },
    EndpointDoc { method: "GET", path: "/_tasks", summary: "List currently running tasks (e.g. long reindex jobs)." },
    EndpointDoc { method: "GET", path: "/api/status", summary: "Kibana server status (requires kbn-xsrf header, handled automatically)." },
    EndpointDoc { method: "GET", path: "/api/saved_objects/_find?type=dashboard", summary: "List Kibana saved objects, e.g. dashboards." },
    EndpointDoc { method: "GET", path: "/api/data_views", summary: "List Kibana data views (index patterns)." },
];

pub fn lookup(method: &str, path: &str) -> Option<&'static EndpointDoc> {
    ENDPOINTS
        .iter()
        .find(|e| e.method.eq_ignore_ascii_case(method) && paths_match(e.path, path))
}

/// Very loose matcher: treats `{param}` segments in the catalog path as wildcards.
fn paths_match(pattern: &str, actual: &str) -> bool {
    let actual = actual.split('?').next().unwrap_or(actual);
    let pattern_segs: Vec<&str> = pattern.trim_matches('/').split('/').collect();
    let actual_segs: Vec<&str> = actual.trim_matches('/').split('/').collect();
    if pattern_segs.len() != actual_segs.len() {
        return false;
    }
    pattern_segs.iter().zip(actual_segs.iter()).all(|(p, a)| {
        (p.starts_with('{') && p.ends_with('}')) || p.eq_ignore_ascii_case(a)
    })
}
