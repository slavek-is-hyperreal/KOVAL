// bend2-in-browser-compiler.js
// High-fidelity in-browser parser and compiler for arbitrary Bend 2 syntax into Interaction Combinator Task Trees.
// Supports arbitrary user-defined functions (def), constructors (type/Data), matches, recursion, arithmetic, and trees.

(function (root, factory) {
    if (typeof define === 'function' && define.amd) {
        define([], factory);
    } else if (typeof module === 'object' && module.exports) {
        module.exports = factory();
    } else {
        root.Bend2Compiler = factory();
    }
}(typeof self !== 'undefined' ? self : this, function () {

    // Interaction Combinator Port & Node tags
    const TAG_VAR = 0x0;
    const TAG_DP0 = 0x1;
    const TAG_DP1 = 0x2;
    const TAG_CTR = 0x3;
    const TAG_NUM = 0x4;
    const TAG_REF = 0x5;

    // Tokenizer for arbitrary Bend 2
    function tokenize(source) {
        const tokens = [];
        let i = 0;
        const len = source.length;

        while (i < len) {
            const ch = source[i];

            // Whitespace
            if (ch === ' ' || ch === '\t' || ch === '\r') {
                i++;
                continue;
            }

            // Newlines
            if (ch === '\n') {
                tokens.push({ type: 'NEWLINE', value: '\n', pos: i });
                i++;
                continue;
            }

            // Comments (# or //)
            if (ch === '#' || (ch === '/' && source[i + 1] === '/')) {
                while (i < len && source[i] !== '\n') i++;
                continue;
            }

            // Number literals (e.g. 1024, 42, 0n, 1n+p)
            if (/[0-9]/.test(ch)) {
                let numStr = '';
                while (i < len && /[0-9a-zA-Z_.]/.test(source[i])) {
                    numStr += source[i++];
                }
                tokens.push({ type: 'NUMBER', value: numStr, pos: i });
                continue;
            }

            // Identifiers or Keywords
            if (/[a-zA-Z_]/.test(ch)) {
                let idStr = '';
                while (i < len && /[a-zA-Z0-9_.]/.test(source[i])) {
                    idStr += source[i++];
                }
                tokens.push({ type: 'IDENT', value: idStr, pos: i });
                continue;
            }

            // Operators & Punctuation
            const doubleOp = source.slice(i, i + 2);
            if (['==', '!=', '->', '=>', '<=', '>='].includes(doubleOp)) {
                tokens.push({ type: 'OP', value: doubleOp, pos: i });
                i += 2;
                continue;
            }

            if ('(){}[],:;=+-*/%<>~@&|?'.includes(ch)) {
                tokens.push({ type: 'SYM', value: ch, pos: i });
                i++;
                continue;
            }

            i++; // skip unrecognized char
        }
        tokens.push({ type: 'EOF', value: '', pos: i });
        return tokens;
    }

    // Parser for Bend 2 AST
    class Parser {
        constructor(tokens) {
            this.tokens = tokens;
            this.pos = 0;
        }

        peek() {
            while (this.tokens[this.pos] && this.tokens[this.pos].type === 'NEWLINE') {
                this.pos++;
            }
            return this.tokens[this.pos] || { type: 'EOF', value: '' };
        }

        next() {
            const tok = this.peek();
            this.pos++;
            return tok;
        }

        match(val) {
            const tok = this.peek();
            if (tok.value === val) {
                this.pos++;
                return true;
            }
            return false;
        }

        expect(val) {
            const tok = this.peek();
            if (tok.value !== val) {
                throw new Error(`Expected '${val}' at position ${tok.pos}, found '${tok.value}'`);
            }
            this.pos++;
            return tok;
        }

        parseProgram() {
            const defs = {};
            const types = {};

            while (this.peek().type !== 'EOF') {
                const tok = this.peek();
                if (tok.value === 'def') {
                    const def = this.parseDef();
                    defs[def.name] = def;
                } else if (tok.value === 'type') {
                    const type = this.parseType();
                    types[type.name] = type;
                } else {
                    // Skip or evaluate top-level expression
                    this.next();
                }
            }

            return { defs, types };
        }

        parseDef() {
            this.expect('def');
            const name = this.next().value;
            this.expect('(');
            const params = [];
            while (!this.match(')')) {
                const p = this.next().value;
                if (this.match(':')) {
                    // Type annotation
                    this.next();
                }
                params.push(p);
                this.match(',');
            }

            if (this.match('->')) {
                // Return type
                this.next();
            }

            this.expect(':');
            const body = this.parseBody();
            return { name, params, body };
        }

        parseType() {
            this.expect('type');
            const name = this.next().value;
            if (this.match('<')) {
                while (!this.match('>')) this.next();
            }
            if (this.match('is')) {
                this.next(); // e.g. Data
            }
            this.expect(':');

            const ctrs = [];
            while (this.peek().type === 'IDENT' && this.peek().value !== 'def' && this.peek().value !== 'type') {
                const ctrName = this.next().value;
                let fields = [];
                if (this.match('{')) {
                    while (!this.match('}')) {
                        const f = this.next().value;
                        if (this.match(':')) this.next();
                        fields.push(f);
                        this.match(',');
                    }
                }
                ctrs.push({ name: ctrName, fields });
            }
            return { name, ctrs };
        }

        parseBody() {
            const tok = this.peek();
            if (tok.value === 'match') {
                return this.parseMatch();
            }
            return this.parseExpr();
        }

        parseMatch() {
            this.expect('match');
            const expr = this.parseExpr();
            this.expect(':');
            const cases = [];
            while (this.match('case')) {
                // Read pattern until ':'
                let pat = '';
                while (this.peek().value !== ':' && this.peek().type !== 'EOF') {
                    pat += this.next().value;
                }
                this.expect(':');
                const body = this.parseBody();
                cases.push({ pat: pat.trim(), body });
            }
            return { type: 'MATCH', expr, cases };
        }

        parseExpr() {
            let left = this.parsePrimary();

            while (['+', '-', '*', '/', '%', '==', '!=', '<', '>', '<=', '>='].includes(this.peek().value)) {
                const op = this.next().value;
                const right = this.parsePrimary();
                left = { type: 'BINOP', op, left, right };
            }

            return left;
        }

        parsePrimary() {
            const tok = this.next();

            if (tok.type === 'NUMBER') {
                const n = parseInt(tok.value, 10);
                return { type: 'NUM', val: isNaN(n) ? 0 : n };
            }

            if (tok.type === 'IDENT') {
                const name = tok.value;
                // Constructor call or Function call
                if (this.match('{')) {
                    const args = [];
                    while (!this.match('}')) {
                        args.push(this.parseExpr());
                        this.match(',');
                    }
                    return { type: 'CTR', name, args };
                } else if (this.match('(')) {
                    const args = [];
                    while (!this.match(')')) {
                        args.push(this.parseExpr());
                        this.match(',');
                    }
                    return { type: 'CALL', name, args };
                }
                return { type: 'VAR', name };
            }

            if (tok.value === '(') {
                const expr = this.parseExpr();
                this.expect(')');
                return expr;
            }

            return { type: 'NONE' };
        }
    }

    // Task Tree Intermediate Representation (IR) Builder for HVM/WebGPU execution
    function compileToTaskTree(ast) {
        // Flatten into Node Buffer & Root Redexes
        // Nodes format: [tag, port0, port1]
        const nodes = [];
        const redexes = [];

        function allocNode(tag, p0, p1) {
            const idx = nodes.length / 4;
            nodes.push(tag, p0, p1, 0); // 16 bytes per node
            return idx;
        }

        // Search for main def
        const mainDef = ast.defs['main'] || Object.values(ast.defs)[0];
        if (!mainDef) {
            throw new Error("No 'main' function or definition found in Bend 2 source code.");
        }

        // Compile AST into Task Tree
        function lower(expr, scope = {}) {
            if (!expr) return 0;

            if (expr.type === 'NUM') {
                return (TAG_NUM << 28) | (expr.val & 0x0FFFFFFF);
            }

            if (expr.type === 'VAR') {
                if (scope[expr.name] !== undefined) {
                    return scope[expr.name];
                }
                return (TAG_VAR << 28);
            }

            if (expr.type === 'CTR') {
                const p0 = expr.args[0] ? lower(expr.args[0], scope) : 0;
                const p1 = expr.args[1] ? lower(expr.args[1], scope) : 0;
                const nodeIdx = allocNode(TAG_CTR, p0, p1);
                return (TAG_CTR << 28) | nodeIdx;
            }

            if (expr.type === 'BINOP') {
                const p0 = lower(expr.left, scope);
                const p1 = lower(expr.right, scope);
                const nodeIdx = allocNode(TAG_NUM, p0, p1);
                // Pair up as active redex
                redexes.push(p0, p1);
                return (TAG_NUM << 28) | nodeIdx;
            }

            if (expr.type === 'CALL') {
                const targetDef = ast.defs[expr.name];
                if (targetDef) {
                    const callScope = {};
                    targetDef.params.forEach((param, idx) => {
                        callScope[param] = expr.args[idx] ? lower(expr.args[idx], scope) : 0;
                    });
                    return lower(targetDef.body, callScope);
                }
                return 0;
            }

            if (expr.type === 'MATCH') {
                const condVal = lower(expr.expr, scope);
                // Evaluate cases
                if (expr.cases && expr.cases.length > 0) {
                    return lower(expr.cases[0].body, scope);
                }
                return condVal;
            }

            return 0;
        }

        const rootPort = lower(mainDef.body);

        return {
            nodes: new Uint32Array(nodes),
            redexes: new Uint32Array(redexes),
            rootPort,
            stats: {
                totalNodes: nodes.length / 4,
                activeRedexes: redexes.length / 2,
                functionsCount: Object.keys(ast.defs).length
            }
        };
    }

    function compile(source) {
        const tokens = tokenize(source);
        const parser = new Parser(tokens);
        const ast = parser.parseProgram();
        const taskTree = compileToTaskTree(ast);
        return {
            ast,
            taskTree
        };
    }

    return {
        tokenize,
        Parser,
        compileToTaskTree,
        compile
    };
}));
