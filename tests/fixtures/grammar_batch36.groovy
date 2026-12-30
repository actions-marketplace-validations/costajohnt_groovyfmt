// Forms from issues 408 and 345: a lone `;` as a loop's body, and a generic method with a
// bound after a field's value.
class Batch36 {
    def loops(xs, x) {
        for (i in xs);
        for (def i : xs) ;
        do ; while (x)
        do; while (x.next())
        if (x) for (i in xs); else x()
        while (x) for (i in xs) if (i) do ; while (i())
        [x].each { }
    }

    int a = 1
    <T extends Comparable> T first(T x) { x }

    def b = loops([], a) // a call
    /* and */ <T, U extends List<T>> U second(U x) { x }

    boolean c = a
        < 2
}
