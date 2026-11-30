//! `serve` and `route:list`.

#[allow(unused_imports)]
use super::*;

builtin!(
    Serve,
    "serve",
    "Serve the application over HTTP",
    |cmd| cmd
        .arg(Arg::new("host").long("host"))
        .arg(Arg::new("port").long("port").short('p')),
    |app, args| {
        let host = args
            .get_one::<String>("host")
            .cloned()
            .unwrap_or_else(|| app.config().string("app.host", "127.0.0.1"));
        let port = args
            .get_one::<String>("port")
            .cloned()
            .unwrap_or_else(|| app.config().int("app.port", 8000).to_string());
        let addr: SocketAddr = format!("{host}:{port}")
            .parse()
            .map_err(|e| Error::msg(format!("bad address: {e}")))?;
        let listener = tokio::net::TcpListener::bind(addr).await?;
        println!(
            "\n  {} running on http://{addr}  (Ctrl+C to stop)\n",
            app.name()
        );
        axum::serve(
            listener,
            app.http()
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown_signal())
        .await?;
        Ok(())
    }
);

builtin!(
    RouteList,
    "route:list",
    "List all registered routes",
    |cmd| cmd.arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
    |app, args| {
        let routes = app.routes().map(|t| t.routes.clone()).unwrap_or_default();
        if args.get_flag("json") {
            println!("{}", serde_json::to_string_pretty(&routes)?);
            return Ok(());
        }
        let rows = routes
            .into_iter()
            .map(|r| {
                vec![
                    r.method,
                    r.path,
                    r.name.unwrap_or_default(),
                    r.middleware.join(","),
                ]
            })
            .collect();
        print_table(&["METHOD", "URI", "NAME", "MIDDLEWARE"], rows);
        Ok(())
    }
);
