// Forms from issue 472: modifiers with `def` on a local variable, a comma after the last
// index, a named argument with a key in parentheses, and a name after a quoted command name.
def private  a=1
def static b
def private static final C = 1,D = 2
def final A.B c=a.g()
def final String d = 'x'
private static def String e = 'y', f
def private
    g = 1

class Batch37 {
    Batch37(private Log log, public int size,List<String> names) { }

    def locals(x) {
        def private  y = x // a value
        def protected Map<String, List> z = [a: 1,
            b: 2]
        def static /* none */ n
        private def m = sh script: 'x', returnStdout: true
        x.each { def private k = it; def final Map.Entry l = k
            [k, l] }
        x.each { def final p, q -> p }
        for (def private i = 0; i < 1; i++) { }
        if (x) def private o = 1
        else z(n, m)
    }

    def server = new Server()[
        port: 1,
        handler: {
            run()
        },
    ].start()
    def two = server[1, 2 , ]

    def pages(x) {
        href 'page', (TITLE): 'Back',(TEXT) :x ?: 'none',
            params: [(A): x, b: x]
        page.href name, (TITLE + 'x'): [
            1,
        ]
        def y = input 'name', x, (TITLE): 'Name'
        'error-page' {
            if (x)
                'error-code' key
            else
                'exception-type' key
            "$x"   key // c
            'location' page
        }
        'a'
        x
    }
}
