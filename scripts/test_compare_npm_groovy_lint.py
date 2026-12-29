"""python3 -I scripts/test_compare_npm_groovy_lint.py: the checks that keep a project's code from running."""
import json, os, tempfile, unittest

SRC = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'compare-npm-groovy-lint.py')).read()
M = {'__name__': 'checks'}
try:
    exec(compile(SRC, 'compare-npm-groovy-lint.py', 'exec'), M)
except SystemExit:
    pass


class Checks(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.root, self.own = t.name + '/project', t.name + '/lib'
        os.makedirs(self.root)
        os.makedirs(self.own)
        self.write('../lib/.groovylintrc-recommended.json', '{}')

    def write(self, name, text):
        with open(f'{self.root}/{name}', 'w') as o:
            o.write(text)
        return f'{self.root}/{name}'

    def refused(self, f, *a):
        with self.assertRaises(M['Refused']):
            f(*a)

    def test_copy(self):
        """From the sandbox come only regular files that went in, and nothing by way of a link."""
        back, to, secret = self.root + '/../back', self.root + '/../to', self.write('../secret', 'secret')
        os.makedirs(self.root + '/d/.git')
        for f in 'a', 'd/b', 'd/c', 'd/.git/x':
            self.write(f, 'old')
        M['copy'](self.root, back)
        os.remove(back + '/a')
        os.symlink(secret, back + '/a')
        os.rename(back + '/d', back + '/e')
        os.symlink(back + '/e', back + '/d')
        os.makedirs(back + '/f')
        for f in 'new', 'f/b':
            self.write('../back/' + f, 'x')
        self.write('g', 'old')
        self.write('../back/g', 'fixed')
        os.mkfifo(back + '/pipe')
        M['copy'](back, to, like=self.root)
        self.assertEqual([(os.path.relpath(d, to), fs) for d, _, fs in os.walk(to)], [('.', ['g'])])
        self.assertEqual(open(to + '/g').read(), 'fixed')
        os.symlink(self.root, self.root + '/../link')
        self.refused(M['copy'], self.root + '/../link', to)

    def test_asttest(self):
        for s in ('@ASTTest(value = { x() })', '@  ASTTest({ })', '@groovy.transform.ASTTest({ })', '@\\u0041STTest({ })',
                  '@AST\\uuu0054est({ })', '\\u0040 \\u0041\\u0053TTest({ })', 'import groovy.transform.ASTTest as Fine'):
            self.write('A.nf', s + '\nclass A { }\n')
            self.refused(M['check_tree'], self.root)
        self.write('A.nf', "import groovy.transform.ToString\n@ToString class A { String s = '\\u0041' }\n")
        M['check_tree'](self.root)

    def test_encodings(self):
        for data in ('class A { }'.encode('utf-16'), 'class A { }'.encode('utf-16-be'), b'\xfe\xffx', 'class A { }'.encode('utf-32'), b'x\0'):
            self.refused(M['check_source'], 'a/Jenkinsfile', data)
        M['check_source']('a/x.jar', b'x\0')
        M['check_source']('a/A.groovy', 'def é = 1'.encode())

    def test_links(self):
        os.symlink('.', self.root + '/inside')
        M['check_tree'](self.root)
        os.symlink('/etc/hostname', self.root + '/A.groovy')
        self.refused(M['check_tree'], self.root)

    def config(self, text, name='.groovylintrc.json'):
        M['check_config'](self.root, self.write(name, text), self.own)

    def test_configurations(self):
        self.config('{"extends": "recommended", // a comment\n "rules": {"basic.DeadCode": "off", "NoDef": {"x": "http://a"}}}')
        for c in ({'extends': '../x'}, {'extends': ['recommended', 'https://a/b']}, {'extends': 'mine'},
                  {'codenarcRulesets': 'rules.groovy'}, {'rules': {'com.example.MyRule': 'error'}}):
            self.refused(self.config, json.dumps(c))
        for name in ('.groovylintrc.js', '.groovylintrc.cjs', 'package.json', '.groovylintrc.groovy'):
            self.refused(self.config, '{}', name)
        self.refused(M['check_config'], self.root, self.root + '/missing/.groovylintrc.json', self.own)
        os.remove(self.root + '/.groovylintrc.json')
        os.symlink(self.own + '/.groovylintrc-recommended.json', self.root + '/.groovylintrc.json')
        self.refused(M['check_config'], self.root, self.root + '/.groovylintrc.json', self.own)


if __name__ == '__main__':
    unittest.main()
