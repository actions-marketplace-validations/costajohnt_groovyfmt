def f(boolean x, String p) {
    return x ? "| grep -F \"${p}+\"" : ""
}
