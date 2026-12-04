-- Schema
CREATE TABLE users (
    id BIGSERIAL PRIMARY KEY,
    name VARCHAR(100) NOT NULL DEFAULT 'it''s me',
    "order" INTEGER,
    created TIMESTAMP DEFAULT now()
);

/* Queries */
select u.name, count(*) as total
from users u
left join orders o on o.user_id = u.id
where u.created > '2024-01-01' and o.amount >= 10.5e2
group by u.name
having count(*) > 1
order by total desc
limit 10;

SELECT CASE WHEN active THEN 'yes' ELSE 'no' END FROM [dbo].[Users] WHERE id = @id;
UPDATE users SET name = :name, flags = E'a\tb' WHERE id = $1 AND tag::text IS NOT NULL;
INSERT INTO log (msg) VALUES (N'naïve'), (NULL), (TRUE);
DECLARE @@total INT = 0;
/* a block
   comment */ SELECT 1;
SELECT 'a string
over lines' AS note;
CREATE FUNCTION one() RETURNS int AS $$
  BEGIN RETURN 1; END;
$$ LANGUAGE plpgsql;
SELECT $tag$text$tag$;

-- PostgreSQL
CREATE EXTENSION IF NOT EXISTS citext;
CREATE TYPE mood AS ENUM ('sad', 'ok');
CREATE TABLE tags (
    id int8 GENERATED ALWAYS AS IDENTITY,
    label citext NOT NULL,
    hits int4range,
    seen tstzrange DEFAULT tstzrange(now(), NULL),
    addr inet
);
CREATE INDEX CONCURRENTLY tags_label ON tags (label) INCLUDE (hits);

CREATE OR REPLACE FUNCTION public.upsert_tag (p_label text) RETURNS SETOF record
LANGUAGE plpgsql SECURITY DEFINER STABLE AS $body$
DECLARE n integer;
BEGIN
    INSERT INTO tags (label) VALUES (p_label)
    ON CONFLICT (label) DO UPDATE SET hits = EXCLUDED.hits RETURNING id INTO n;
    GET DIAGNOSTICS n = ROW_COUNT;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'no tag %', p_label USING ERRCODE = 'P0002';
    END IF;
    FOR n IN SELECT id FROM tags LOOP
        CONTINUE WHEN n < 0;
        PERFORM pg_notify('tags', n::text);
    END LOOP;
    RETURN QUERY SELECT coalesce (label, '-'), nullif(n, 0) FROM tags;
END;
$body$;

CREATE TRIGGER tags_touch BEFORE UPDATE ON tags
FOR EACH ROW EXECUTE FUNCTION touch();

SELECT t.label, u.tag, u.n, count(*) FILTER (WHERE u.n > 1)
FROM tags t
CROSS JOIN LATERAL unnest(t.labels) WITH ORDINALITY AS u(tag, n)
WHERE t.label SIMILAR TO 'a%' AND current_timestamp AT TIME ZONE 'UTC' > now()
ORDER BY t.label NULLS LAST
FETCH FIRST 10 ROWS ONLY
FOR UPDATE SKIP LOCKED;
DROP FUNCTION IF EXISTS old_tag;
SELECT CAST(hits AS numeric(10, 2)) FROM tags;
