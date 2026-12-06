# Glossary

The terms that the code comments and the chapters use.

- **Body**: the bytes after the empty line of a response, for example the HTML text of a page.
- **DNS**: the Domain Name System. It changes a host name into IP addresses.
- **File URL**: a URL with the `file` scheme, for example `file:///tmp/a.html`. It names a file on the local disk.
- **Header**: one `Name: value` line in a request or a response. Header names are not case-sensitive.
- **Host**: the name or the IP address of the server, for example `example.com`.
- **HTTP**: the Hypertext Transfer Protocol. A text protocol on top of TCP: the browser sends one request, and the server sends one response.
- **Path**: the part of a URL that names a resource on the server, for example `/docs/a.html`.
- **Port**: a number from 0 to 65535 that selects one program on the server. The default port of `http` is 80.
- **Query**: the part of a URL after '?' that gives parameters, for example `?q=rust`.
- **Request line**: the first line of an HTTP request, for example `GET /index.html HTTP/1.1`.
- **Scheme**: the part of a URL before "://". It selects the protocol, for example `http` or `file`.
- **Status code**: the number in the status line. 2xx is success, 3xx is a redirect, 4xx and 5xx are errors.
- **Status line**: the first line of an HTTP response, for example `HTTP/1.1 200 OK`.
- **TCP**: the Transmission Control Protocol. It gives a reliable stream of bytes between two programs.
- **Timeout**: a time limit for a network step. A step that takes longer fails with an error.
- **URL**: the address of a resource, for example `http://example.com:8080/a.html?q=1`.
