# Views

Templates use Jinja syntax (via `minijinja`) and live in
`resources/views`. `"posts.index"` means `resources/views/posts/index.html`.

```rust,ignore
pub async fn index(views: Views, db: Db) -> Result<Html<String>> {
    let posts = Post::query(&db).latest().get().await?;
    views.render("posts.index", context! { posts })
}
```

```jinja
{% extends "layouts/app.html" %}
{% block content %}
  {% if session('status') %}<div class="flash">{{ session('status') }}</div>{% endif %}
  {% for post in posts %}
    <a href="{{ route('posts.show', post=post.id) }}">{{ post.title }}</a>
  {% endfor %}
  <form method="post" action="{{ route('posts.store') }}">
    {{ csrf_field() }}
    <input name="title" value="{{ old('title') }}">
    {% if error('title') %}<p class="error">{{ error('title') }}</p>{% endif %}
  </form>
{% endblock %}
```

Helpers: `route(name, **params)`, `url(path)`, `asset(path)`, `config(key)`,
`csrf_field()`, `csrf_token()`, `method_field('PUT')`, `old(key, default)`,
`error(field)`, `session(key)` and `trans(key, **replacements)`. The
variables `errors` (field → messages) and `auth_id` are always available.

Output is HTML-escaped automatically. In debug mode templates reload on every
request; set `view.reload` to control it explicitly.

Outside a request, use `app.views()?.render_template(name, ctx)`.
