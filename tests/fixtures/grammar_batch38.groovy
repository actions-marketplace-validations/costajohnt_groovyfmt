// Forms from issue 480: a local variable with a modifier, a type and no value.
private String a
static List<String> b, c = []

def f(x) {
    private String d
    d = x
    private final A.B e // a comment
    public String[] g
    x.each {
        protected Map<String, List> h
        h = it
    }
    private static int i, j = 1,
        k
    private String l() { }
    return d
}

private String m() { }
