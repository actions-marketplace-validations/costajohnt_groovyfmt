def f() {
    String a = """{"x":[{"y":"1",
        "z":"https://example.org/2"}]}"""
    String b = """{"x":[
        {"y":"3"}
    ]}"""
    return a + b
}
