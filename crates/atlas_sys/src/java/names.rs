//! What the connection asks Java for by its name (`connection.rs`, docs/parts/ask.md). `cargo run -p xtask -- abi` looks for each of
//! them in the `android.jar` of the SDK, which also says since which Android it is there.
//!
//! These are Java's own classes, and every Java has them: a test asks a real one that is no phone (docs/parts/ask.md).

super::members! {
    c"java/io/IOException" {
        CONNECTION_FAILED = Class c"class" c"-" from 29;
    }
    c"java/io/InputStream" {
        READ = Method c"read" c"([BII)I" from 29;
    }
    c"java/io/OutputStream" {
        WRITE = Method c"write" c"([B)V" from 29;
    }
    c"java/lang/SecurityException" {
        NOT_ALLOWED = Class c"class" c"-" from 29;
    }
    c"java/lang/String" {
        TEXT = Class c"class" c"-" from 29;
    }
    c"java/lang/Throwable" {
        CAUSE = Method c"getCause" c"()Ljava/lang/Throwable;" from 29;
    }
    c"java/net/InetAddress" {
        ADDRESSES = Static c"getAllByName" c"(Ljava/lang/String;)[Ljava/net/InetAddress;" from 29;
    }
    c"java/net/InetSocketAddress" {
        DOOR = New c"<init>" c"(Ljava/net/InetAddress;I)V" from 29;
    }
    c"java/net/Proxy" {
        NO_PROXY = Field c"NO_PROXY" c"Ljava/net/Proxy;" from 29;
    }
    c"java/net/Socket" {
        SOCKET = New c"<init>" c"(Ljava/net/Proxy;)V" from 29;
        CLOSE = Method c"close" c"()V" from 29;
        CONNECT = Method c"connect" c"(Ljava/net/SocketAddress;I)V" from 29;
        FROM_THERE = Method c"getInputStream" c"()Ljava/io/InputStream;" from 29;
        TO_THERE = Method c"getOutputStream" c"()Ljava/io/OutputStream;" from 29;
        SILENCE_AT_MOST = Method c"setSoTimeout" c"(I)V" from 29;
        HEAR_NO_MORE = Method c"shutdownInput" c"()V" from 29;
    }
    c"java/net/UnknownHostException" {
        UNKNOWN_HOST = Class c"class" c"-" from 29;
    }
    c"java/security/cert/CertificateException" {
        BAD_CERTIFICATE = Class c"class" c"-" from 29;
    }
    c"javax/net/ssl/SSLContext" {
        CONTEXT = Static c"getInstance" c"(Ljava/lang/String;)Ljavax/net/ssl/SSLContext;" from 29;
        FACTORY = Method c"getSocketFactory" c"()Ljavax/net/ssl/SSLSocketFactory;" from 29;
        BEGIN = Method c"init" c"([Ljavax/net/ssl/KeyManager;[Ljavax/net/ssl/TrustManager;Ljava/security/SecureRandom;)V" from 29;
    }
    c"javax/net/ssl/SSLException" {
        NOT_SECRET = Class c"class" c"-" from 29;
    }
    c"javax/net/ssl/SSLParameters" {
        WHOSE_NAME_COUNTS = Method c"setEndpointIdentificationAlgorithm" c"(Ljava/lang/String;)V" from 29;
        VERSIONS = Method c"setProtocols" c"([Ljava/lang/String;)V" from 29;
    }
    c"javax/net/ssl/SSLSocket" {
        PARAMETERS = Method c"getSSLParameters" c"()Ljavax/net/ssl/SSLParameters;" from 29;
        TAKE_PARAMETERS = Method c"setSSLParameters" c"(Ljavax/net/ssl/SSLParameters;)V" from 29;
        HANDSHAKE = Method c"startHandshake" c"()V" from 29;
    }
    c"javax/net/ssl/SSLSocketFactory" {
        SECRET_ON_TOP = Method c"createSocket" c"(Ljava/net/Socket;Ljava/lang/String;IZ)Ljava/net/Socket;" from 29;
    }
}
