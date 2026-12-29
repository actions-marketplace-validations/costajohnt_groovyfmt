def f(String k) {
    def n
    if ((n = k =~ /^switch:(\d+)$/)) {
        return n[0][1]
    }
    return null
}
